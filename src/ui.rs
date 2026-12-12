use crate::chart::{self, Navigation, View};
use crate::climate::{
    self, Chart, ChartSettings, Dataset, Extrema, Interval, Mode, Overlay, OverlayKind, SeriesKey,
    MONTHS,
};
use crate::export::{self, Figure, Report};
use crate::source::{self, Catalog, Location, StationProgress};
use base64::{engine::general_purpose::STANDARD, Engine};
use eframe::egui::{
    self, Color32, FontId, RichText, ScrollArea, Stroke, TextEdit, TextStyle, TextureHandle,
    TextureOptions,
};
use serde::Deserialize;
use std::sync::mpsc::{self, Receiver};

const SAVED_DATASETS: &[&str] = &[
    include_str!("../assets/moscow.json"),
    include_str!("../assets/leningrad.json"),
    include_str!("../assets/belarus.json"),
    include_str!("../assets/kazakhstan.json"),
    include_str!("../assets/japan.json"),
];
const QUESTIONS: &str = include_str!("../assets/questions.json");
const ACCENT: Color32 = Color32::from_rgb(35, 83, 124);
const INK: Color32 = Color32::from_rgb(26, 44, 64);
const SECONDARY: Color32 = Color32::from_rgb(76, 97, 119);
const PAPER: Color32 = Color32::WHITE;
const BACKGROUND: Color32 = Color32::from_rgb(239, 244, 249);
const CARD_BORDER: Color32 = Color32::from_rgb(208, 220, 232);
const FIELD_FILL: Color32 = Color32::from_rgb(247, 250, 253);
const FIELD_BORDER: Color32 = Color32::from_rgb(142, 161, 181);

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Setup,
    Chart,
    Report,
    Questions,
}

enum Job {
    Catalog(Result<Catalog, String>),
    Dataset(Result<Dataset, String>),
}

struct StationSearch {
    updates: Receiver<StationProgress>,
    total: usize,
    checked: usize,
    active: Vec<(usize, String)>,
}

impl StationSearch {
    fn show(&mut self, ui: &mut egui::Ui) {
        for update in self.updates.try_iter() {
            match update {
                StationProgress::Listed(total) => self.total = total,
                StationProgress::Checking { index, name } => self.active.push((index, name)),
                StationProgress::Checked(index) => {
                    self.checked += 1;
                    self.active.retain(|(active, _)| *active != index);
                }
            }
        }
        form_card(ui, |ui| {
            if self.total == 0 {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Загружаю список станций…");
                });
                return;
            }
            let count = ui.strong(format!(
                "Проверено станций — {} из {}",
                self.checked, self.total
            ));
            ui.scope(|ui| {
                ui.visuals_mut().extreme_bg_color = CARD_BORDER;
                ui.add(
                    egui::ProgressBar::new(self.checked as f32 / self.total as f32)
                        .desired_height(12.0)
                        .fill(ACCENT),
                )
                .labelled_by(count.id);
            });
            if let Some((_, name)) = self.active.last() {
                ui.label(format!("Проверяю станцию «{name}»"));
            } else if self.checked == self.total {
                ui.label("Подбираю станции для графика…");
            }
        });
    }
}

#[derive(Default)]
struct Fields {
    student: String,
    group: String,
    number: String,
    title: String,
    goal: String,
    theory: String,
    results: String,
    conclusion: String,
    answers: Vec<String>,
}

struct AnalysisChoice {
    kind: OverlayKind,
    segment: Option<usize>,
    range: Option<Interval>,
    lines: Vec<(SeriesKey, String, bool)>,
    grouped: bool,
}

struct PreviousAnalysis {
    overlays: Vec<Overlay>,
    extrema: usize,
    extrema_per_series: bool,
    segments: Vec<Interval>,
    selected_segment: Option<usize>,
    bounds: [String; 2],
}

struct SavedFigure {
    title: String,
    preview: TextureHandle,
    png: String,
}

struct Picker {
    country: Option<Location>,
    countries: Option<Catalog>,
    catalog: Option<Catalog>,
    search: String,
    selected: Option<String>,
    by_link: bool,
    manual: String,
    manual_error: String,
    error: String,
}

enum PickerAction {
    Stay,
    Confirm,
    Close,
    Back,
    Retry,
    OpenCountry(Location),
    Pick(String, String),
}

impl Picker {
    fn new() -> Self {
        Self {
            country: None,
            countries: None,
            catalog: None,
            search: String::new(),
            selected: None,
            by_link: false,
            manual: String::new(),
            manual_error: String::new(),
            error: String::new(),
        }
    }
}

#[derive(Deserialize)]
struct MaterialBlock {
    heading: bool,
    events: Vec<MaterialEvent>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum MaterialEvent {
    Text { text: String },
    Image { image: String },
}

struct Material {
    name: &'static str,
    filename: &'static str,
    docx: &'static [u8],
    blocks: Vec<(bool, Vec<MaterialPart>)>,
}

enum MaterialPart {
    Text(String),
    Image(TextureHandle),
}

pub struct Lab {
    tab: Tab,
    fields: Fields,
    questions: Vec<String>,
    location: Option<(String, String)>,
    picker: Option<Picker>,
    saved_choices: Option<Vec<Dataset>>,
    material: Option<Material>,
    job: Option<Receiver<Job>>,
    station_search: Option<StationSearch>,
    dataset: Option<Dataset>,
    selected: Vec<bool>,
    mode: Mode,
    months: [bool; 13],
    from: String,
    to: String,
    years: Vec<i32>,
    year_picker: Option<Vec<i32>>,
    segment_from: String,
    segment_to: String,
    segments: Vec<Interval>,
    selected_segment: Option<usize>,
    view: View,
    analysis_choice: Option<AnalysisChoice>,
    overlays: Vec<Overlay>,
    extrema: usize,
    extrema_per_series: bool,
    undo: Vec<PreviousAnalysis>,
    plot: Option<Chart>,
    figures: Vec<SavedFigure>,
    setup_message: String,
    chart_message: String,
    report_message: String,
}

impl Lab {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        Self::from_context(&cc.egui_ctx)
    }

    fn from_context(context: &egui::Context) -> Self {
        context.set_visuals(egui::Visuals::light());
        context.style_mut(|style| {
            for (name, size) in [
                (TextStyle::Small, 13.0),
                (TextStyle::Body, 16.0),
                (TextStyle::Button, 15.0),
                (TextStyle::Heading, 26.0),
            ] {
                style.text_styles.insert(name, FontId::proportional(size));
            }
            style.spacing.item_spacing = egui::vec2(10.0, 10.0);
            style.spacing.interact_size.y = 34.0;
            style.spacing.button_padding = egui::vec2(12.0, 7.0);
            let visuals = &mut style.visuals;
            visuals.panel_fill = BACKGROUND;
            visuals.extreme_bg_color = FIELD_FILL;
            visuals.selection.bg_fill = Color32::from_rgb(209, 229, 248);
            visuals.selection.stroke = Stroke::new(2.0_f32, ACCENT);
            visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, INK);
            visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, INK);
            visuals.widgets.inactive.bg_fill = PAPER;
            visuals.widgets.inactive.weak_bg_fill = PAPER;
            visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, FIELD_BORDER);
            visuals.widgets.inactive.corner_radius = 6.into();
            visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT);
            visuals.widgets.hovered.corner_radius = 6.into();
            visuals.widgets.active.bg_stroke = Stroke::new(2.0_f32, ACCENT);
            visuals.widgets.active.corner_radius = 6.into();
        });
        let questions: Vec<String> =
            serde_json::from_str(QUESTIONS).expect("bundled control questions");
        let mut fields = Fields::default();
        fields.answers.resize(questions.len(), String::new());
        Self {
            tab: Tab::Setup,
            fields,
            questions,
            location: None,
            picker: None,
            saved_choices: None,
            material: None,
            job: None,
            station_search: None,
            dataset: None,
            selected: Vec::new(),
            mode: Mode::Annual,
            months: [false; 13],
            from: String::new(),
            to: String::new(),
            years: Vec::new(),
            year_picker: None,
            segment_from: String::new(),
            segment_to: String::new(),
            segments: Vec::new(),
            selected_segment: None,
            view: View::default(),
            analysis_choice: None,
            overlays: Vec::new(),
            extrema: 0,
            extrema_per_series: false,
            undo: Vec::new(),
            plot: None,
            figures: Vec::new(),
            setup_message: String::new(),
            chart_message: String::new(),
            report_message: String::new(),
        }
    }

    fn start_job(&mut self, context: &egui::Context, work: impl FnOnce() -> Job + Send + 'static) {
        if self.job.is_some() {
            return;
        }
        let (sender, receiver) = mpsc::channel();
        self.job = Some(receiver);
        let context = context.clone();
        std::thread::spawn(move || {
            let _ = sender.send(work());
            context.request_repaint();
        });
    }

    fn poll_job(&mut self, context: &egui::Context) {
        let Some(rx) = &self.job else { return };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.job = None;
                self.station_search = None;
                let message = "Загрузка прервана. Попробуйте ещё раз.".to_owned();
                if let Some(picker) = &mut self.picker {
                    picker.error = message;
                } else {
                    self.setup_message = message;
                }
                return;
            }
        };
        self.job = None;
        self.station_search = None;
        match result {
            Job::Dataset(Ok(data)) => self.use_data(context, data),
            Job::Dataset(Err(error)) => self.setup_message = error,
            Job::Catalog(result) => {
                if let Some(picker) = &mut self.picker {
                    match result {
                        Ok(catalog) => picker.catalog = Some(catalog),
                        Err(error) => picker.error = error,
                    }
                }
            }
        }
    }

    fn use_data(&mut self, context: &egui::Context, data: Dataset) {
        self.setup_message.clear();
        self.selected = vec![false; data.stations.len()];
        self.selected[0] = true;
        self.dataset = Some(data);
        self.reset_chart();
        self.refresh_chart(context);
        self.tab = Tab::Chart;
    }

    fn reset_chart(&mut self) {
        self.from.clear();
        self.to.clear();
        self.years.clear();
        self.year_picker = None;
        self.months = [false; 13];
        self.mode = Mode::Annual;
        self.clear_analysis();
    }

    fn clear_analysis(&mut self) {
        self.overlays.clear();
        self.undo.clear();
        self.extrema = 0;
        self.segments.clear();
        self.analysis_choice = None;
        self.view = View::default();
        self.clear_segment();
    }

    fn clear_segment(&mut self) {
        self.segment_from.clear();
        self.segment_to.clear();
        self.selected_segment = None;
        self.view.set_mode(Navigation::Pan);
    }

    fn selected_ids(&self) -> Vec<usize> {
        self.selected
            .iter()
            .enumerate()
            .filter_map(|(id, &yes)| yes.then_some(id))
            .collect()
    }

    fn settings(&self) -> Result<ChartSettings, String> {
        fn year(input: &str) -> Result<Option<i32>, String> {
            if input.trim().is_empty() {
                return Ok(None);
            }
            input
                .trim()
                .parse::<i32>()
                .map(Some)
                .map_err(|_| "Укажите годы целыми числами.".into())
        }
        let extrema = [
            Extrema::None,
            Extrema::Both,
            Extrema::Minima,
            Extrema::Maxima,
        ][self.extrema];
        Ok(ChartSettings {
            stations: self.selected_ids(),
            from: year(&self.from)?,
            to: year(&self.to)?,
            years: self.years.clone(),
            months: self
                .months
                .iter()
                .enumerate()
                .filter_map(|(i, &yes)| yes.then_some(i))
                .collect(),
            mode: self.mode,
            overlays: self.overlays.clone(),
            extrema,
            extrema_ranges: self.segments.clone(),
            extrema_per_series: self.extrema_per_series,
        })
    }

    fn refresh_chart(&mut self, context: &egui::Context) {
        let result = self.settings().and_then(|settings| {
            let data = self.dataset.as_ref().ok_or("Сначала загрузите станции.")?;
            climate::chart(data, &settings)
        });
        match result {
            Ok(plot) => {
                self.chart_message.clear();
                if self.view.bounds.is_none() {
                    self.view.reset(&plot);
                }
                self.plot = Some(plot);
            }
            Err(error) => {
                self.chart_message = error;
                self.plot = None;
            }
        }
        context.request_repaint();
    }

    fn show_setup(&mut self, ui: &mut egui::Ui) {
        page_heading(ui, "Данные лабораторной",
            "Выберите страну или регион. Программа предложит до пяти станций с самыми длинными рядами наблюдений.");
        let searching = self.station_search.is_some();
        form_card(ui, |ui| {
            let label = ui.strong("ФИО");
            ui.add_enabled(
                !searching,
                text_area(&mut self.fields.student, 2, "Фамилия, имя, отчество"),
            )
            .labelled_by(label.id);
            ui.label(
                RichText::new("Если вас несколько, разделите ФИО запятыми или переносами строк.")
                    .small()
                    .color(SECONDARY),
            );
            ui.add_space(8.0);
            let label = ui.strong("Группа");
            ui.add_enabled(
                !searching,
                text_input(&mut self.fields.group, "Номер или название группы")
                    .desired_width(280.0),
            )
            .labelled_by(label.id);
            ui.add_space(8.0);
            let label = ui.strong("Страна / регион");
            let mut name = self
                .location
                .as_ref()
                .map(|(name, url)| if name.is_empty() { url } else { name })
                .or_else(|| self.dataset.as_ref().map(|data| &data.region))
                .map(String::as_str)
                .unwrap_or("");
            let open_picker = ui
                .horizontal(|ui| {
                    let width = ui.available_width() - 188.0 - ui.spacing().item_spacing.x;
                    ui.add(text_input(&mut name, "Регион не выбран").desired_width(width))
                        .labelled_by(label.id);
                    ui.add_enabled(
                        self.job.is_none(),
                        egui::Button::new("Выбрать из списка").min_size(egui::vec2(166.0, 36.0)),
                    )
                    .clicked()
                })
                .inner;
            if open_picker {
                self.picker = Some(Picker::new());
                self.start_job(ui.ctx(), || Job::Catalog(source::catalog(None)));
            }
        });
        ui.add_space(4.0);
        let has_student_details =
            !self.fields.student.trim().is_empty() && !self.fields.group.trim().is_empty();
        if !has_student_details {
            ui.label("Чтобы найти станции и построить график, заполните ФИО и группу.");
        } else if self.location.is_none() {
            ui.label("Выберите регион для поиска или откройте сохранённые данные.");
        }
        ui.horizontal_wrapped(|ui| {
            let can_load = has_student_details && self.job.is_none();
            if ui
                .add_enabled(
                    can_load && self.location.is_some(),
                    primary("Найти станции и построить график"),
                )
                .clicked()
            {
                let (name, url) = self.location.clone().expect("selected location");
                let context = ui.ctx().clone();
                let (sender, updates) = mpsc::channel();
                self.station_search = Some(StationSearch {
                    updates,
                    total: 0,
                    checked: 0,
                    active: Vec::new(),
                });
                self.setup_message.clear();
                self.start_job(ui.ctx(), move || {
                    Job::Dataset(source::load(&url, &name, |event| {
                        let _ = sender.send(event);
                        context.request_repaint();
                    }))
                });
            }
            if ui
                .add_enabled(can_load, egui::Button::new("Сохранённые данные…"))
                .clicked()
            {
                let choices = SAVED_DATASETS
                    .iter()
                    .map(|json| serde_json::from_str(json))
                    .collect::<Result<Vec<Dataset>, _>>();
                match choices {
                    Ok(data) => self.saved_choices = Some(data),
                    Err(error) => {
                        self.setup_message = format!("Не удалось открыть данные: {error}");
                    }
                }
            }
        });
        if let Some(search) = &mut self.station_search {
            search.show(ui);
        }
        if !self.setup_message.is_empty() {
            ui.label(&self.setup_message);
        }
        ui.add_space(12.0);
        ui.label(
            RichText::new("Авторы лабораторной работы · Жукова Ж. С., Ерофеева В. В.")
                .small()
                .color(SECONDARY),
        );
    }

    fn show_saved_choices(&mut self, context: &egui::Context) {
        let Some(choices) = &mut self.saved_choices else {
            return;
        };
        let mut selected = None;
        let dialog = egui::Modal::new(egui::Id::new("saved-datasets"))
            .frame(card().inner_margin(20))
            .backdrop_color(Color32::from_rgba_unmultiplied(23, 39, 57, 91))
            .show(context, |ui| {
                ui.set_width((context.screen_rect().width() - 72.0).clamp(280.0, 560.0));
                ui.heading("Сохранённые данные");
                ui.label(
                    RichText::new("Выберите набор из пяти станций для работы без интернета.")
                        .color(SECONDARY),
                );
                ScrollArea::vertical()
                    .max_height((context.screen_rect().height() - 200.0).max(100.0))
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for (index, data) in choices.iter().enumerate() {
                            let stations = data
                                .stations
                                .iter()
                                .map(|s| s.name.as_str())
                                .collect::<Vec<_>>()
                                .join(" · ");
                            let mut label = egui::text::LayoutJob::default();
                            label.append(
                                &data.region,
                                0.0,
                                egui::TextFormat::simple(FontId::proportional(17.0), INK),
                            );
                            label.append(
                                &format!("\n{stations}"),
                                0.0,
                                egui::TextFormat::simple(FontId::proportional(14.0), SECONDARY),
                            );
                            let button = egui::Button::new(label)
                                .min_size(egui::vec2(ui.available_width(), 58.0))
                                .wrap();
                            if ui.add(button).clicked() {
                                selected = Some(index);
                            }
                        }
                    });
                ui.button("Отмена").clicked()
            });
        if dialog.should_close() || dialog.inner {
            self.saved_choices = None;
        } else if let Some(index) = selected {
            let data = choices.swap_remove(index);
            self.saved_choices = None;
            self.location = None;
            self.use_data(context, data);
        }
    }

    fn show_picker(&mut self, context: &egui::Context) {
        let Some(picker) = &mut self.picker else {
            return;
        };
        let loading = self.job.is_some();
        let width = (context.screen_rect().width() - 72.0).clamp(280.0, 560.0);
        let list_height = (context.screen_rect().height() * 0.39).clamp(170.0, 300.0);
        let response = egui::Modal::new(egui::Id::new("location-picker"))
            .frame(card().inner_margin(20))
            .backdrop_color(Color32::from_rgba_unmultiplied(23, 39, 57, 91))
            .show(context, |ui| {
                ui.set_width(width);
                ui.heading("Выбор страны или региона");
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut picker.by_link, false, "Из каталога");
                    ui.selectable_value(&mut picker.by_link, true, "По ссылке");
                });
                ui.separator();

                if picker.by_link {
                    let label = ui.strong("Ссылка на список станций");
                    let field = ui
                        .add(
                            text_input(
                                &mut picker.manual,
                                "https://www.pogodaiklimat.ru/history.php?id=jp",
                            )
                            .desired_width(f32::INFINITY),
                        )
                        .labelled_by(label.id);
                    if field.changed() {
                        picker.manual_error.clear();
                    }
                    ui.label(
                        RichText::new("Вставьте адрес страницы со списком метеостанций.")
                            .small()
                            .color(SECONDARY),
                    );
                    if !picker.manual_error.is_empty() {
                        ui.label(RichText::new(&picker.manual_error).color(Color32::DARK_RED));
                    }
                    ui.separator();
                    let enter =
                        field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                    let action =
                        picker_footer(ui, "Использовать ссылку", !picker.manual.trim().is_empty());
                    if matches!(action, PickerAction::Confirm) || enter {
                        return match source::list_url(&picker.manual) {
                            Ok(url) => PickerAction::Pick(String::new(), url.to_string()),
                            Err(error) => {
                                picker.manual_error = error;
                                field.request_focus();
                                PickerAction::Stay
                            }
                        };
                    }
                    return action;
                }

                if let Some(country) = &picker.country {
                    let back = ui
                        .horizontal_wrapped(|ui| {
                            let clicked = ui.button("‹ Все страны").clicked();
                            ui.strong(&country.name);
                            clicked
                        })
                        .inner;
                    if back {
                        return PickerAction::Back;
                    }
                }
                let hint = if picker.country.is_some() {
                    "Найти регион"
                } else {
                    "Найти страну"
                };
                let search = ui.add_enabled(
                    !loading && picker.catalog.is_some(),
                    text_input(&mut picker.search, hint).desired_width(f32::INFINITY),
                );
                if search.changed() {
                    picker.selected = None;
                }

                let query = picker.search.trim().to_lowercase();
                let mut options = Vec::new();
                if let Some(catalog) = &picker.catalog {
                    if catalog.has_stations {
                        if let Some(country) = &picker.country {
                            if query.is_empty()
                                || country.name.to_lowercase().contains(&query)
                                || "вся страна".contains(&query)
                            {
                                options.push((country, "Вся страна"));
                            }
                        }
                    }
                    options.extend(
                        catalog
                            .items
                            .iter()
                            .filter(|location| location.name.to_lowercase().contains(&query))
                            .map(|location| (location, location.name.as_str())),
                    );
                }

                let mut retry = false;
                let mut double_click = false;
                card().fill(FIELD_FILL).inner_margin(6).show(ui, |ui| {
                    ui.set_min_height(list_height);
                    ui.set_width(ui.available_width());
                    if loading || options.is_empty() {
                        ui.add_space(12.0);
                        ui.vertical_centered(|ui| {
                            if loading {
                                ui.spinner();
                                ui.label("Загружаю список…");
                            } else if !picker.error.is_empty() {
                                ui.strong("Каталог недоступен");
                                ui.add(
                                    egui::Label::new(
                                        "Попробуйте ещё раз или перейдите на вкладку «По ссылке».",
                                    )
                                    .wrap(),
                                )
                                .on_hover_text(&picker.error);
                                retry = ui.button("Повторить").clicked();
                            } else if !query.is_empty() {
                                ui.label("По этому запросу ничего не найдено.");
                            } else {
                                ui.label("В каталоге пока нет доступных вариантов.");
                            }
                        });
                    } else {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        let mut scroll = ScrollArea::vertical()
                            .id_salt((
                                "location-list",
                                picker.country.as_ref().map(|country| country.url.as_str()),
                            ))
                            .max_height(list_height)
                            .auto_shrink([false, false]);
                        if search.changed() {
                            scroll = scroll.vertical_scroll_offset(0.0);
                        }
                        scroll.show_rows(ui, 34.0, options.len(), |ui, rows| {
                            ui.with_layout(
                                egui::Layout::top_down_justified(egui::Align::Min),
                                |ui| {
                                    for (location, label) in &options[rows] {
                                        let row = ui.selectable_label(
                                            picker.selected.as_ref() == Some(&location.url),
                                            *label,
                                        );
                                        if row.clicked() {
                                            picker.selected = Some(location.url.clone());
                                        }
                                        double_click |= row.double_clicked();
                                    }
                                },
                            );
                        });
                    }
                });
                if retry {
                    return PickerAction::Retry;
                }
                let selected = options
                    .iter()
                    .find(|(location, _)| picker.selected.as_ref() == Some(&location.url))
                    .map(|(location, _)| *location);
                let enter =
                    search.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                let action = picker_footer(
                    ui,
                    if picker.country.is_some() {
                        "Выбрать"
                    } else {
                        "Далее"
                    },
                    selected.is_some(),
                );
                if matches!(action, PickerAction::Confirm) || double_click || enter {
                    if let Some(location) = selected.or_else(|| {
                        (enter && !query.is_empty() && options.len() == 1).then(|| options[0].0)
                    }) {
                        if let Some(country) = &picker.country {
                            let name = if country.url == location.url {
                                country.name.clone()
                            } else {
                                format!("{} / {}", country.name, location.name)
                            };
                            return PickerAction::Pick(name, location.url.clone());
                        }
                        return PickerAction::OpenCountry(location.clone());
                    }
                    return PickerAction::Stay;
                }
                action
            });

        if response.should_close() {
            self.picker = None;
            self.job = None;
            return;
        }
        let url = match response.inner {
            PickerAction::Stay | PickerAction::Confirm => return,
            PickerAction::Close => {
                self.picker = None;
                self.job = None;
                return;
            }
            PickerAction::Pick(name, url) => {
                self.location = Some((name, url));
                self.setup_message.clear();
                self.picker = None;
                self.job = None;
                return;
            }
            PickerAction::Back => {
                self.job = None;
                picker.country = None;
                picker.catalog = picker.countries.take();
                picker.search.clear();
                picker.selected = None;
                picker.error.clear();
                return;
            }
            PickerAction::OpenCountry(country) => {
                picker.countries = picker.catalog.take();
                let url = country.url.clone();
                picker.country = Some(country);
                picker.search.clear();
                Some(url)
            }
            PickerAction::Retry => picker.country.as_ref().map(|country| country.url.clone()),
        };
        picker.selected = None;
        picker.error.clear();
        picker.catalog = None;
        self.start_job(context, move || {
            Job::Catalog(source::catalog(url.as_deref()))
        });
    }

    fn show_chart(&mut self, ui: &mut egui::Ui, frame: Option<&eframe::Frame>) {
        let Some(data) = &self.dataset else { return };
        let mut save_excel = false;
        let mut add_graph = false;
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.heading(&data.region);
                let note = if data.offline {
                    "Сохранённые данные · работают без сайта".into()
                } else {
                    format!(
                        "Проверено станций: {}. С таблицами: {}. В списке: {}.",
                        data.checked,
                        data.usable,
                        data.stations.len()
                    )
                };
                ui.label(RichText::new(note).small().color(SECONDARY));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let size = egui::vec2(155.0, 32.0);
                add_graph = ui
                    .add_enabled(
                        self.plot.is_some(),
                        primary("Добавить в отчёт").min_size(size),
                    )
                    .clicked();
                save_excel = ui
                    .add_enabled(
                        self.selected.iter().any(|&value| value),
                        egui::Button::new("Экспорт Excel").min_size(size),
                    )
                    .clicked();
            });
        });
        let mut refresh = false;
        let mut reset = false;
        let panel_height = if self.mode == Mode::Monthly {
            212.0
        } else {
            190.0
        };
        ui.columns(2, |columns| {
            card().show(&mut columns[0], |ui| {
                ui.set_min_size(egui::vec2(ui.available_width(), panel_height));
                ui.horizontal(|ui| {
                    ui.strong("Станции");
                    if ui.button("Выбрать все").clicked() {
                        self.selected.fill(true);
                        refresh = true;
                    }
                });
                ui.scope(|ui| {
                    ui.spacing_mut().interact_size.y = 20.0;
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                    let period_width = 106.0;
                    let missing_width = 78.0;
                    let name_width =
                        (ui.available_width() - period_width - missing_width - 20.0).max(85.0);
                    let left = egui::Layout::left_to_right(egui::Align::Center);
                    egui::Grid::new("stations")
                        .striped(true)
                        .spacing([10.0, 3.0])
                        .min_col_width(64.0)
                        .show(ui, |ui| {
                            ui.allocate_ui_with_layout(
                                egui::vec2(name_width, 20.0),
                                left,
                                |cell| {
                                    cell.strong("Метеостанция");
                                },
                            );
                            ui.add_sized(
                                [period_width, 20.0],
                                egui::Label::new(RichText::new("Период").strong()),
                            );
                            ui.add_sized(
                                [missing_width, 20.0],
                                egui::Label::new(RichText::new("Пропуски").strong()),
                            );
                            ui.end_row();
                            for (station, enabled) in data.stations.iter().zip(&mut self.selected) {
                                refresh |= ui
                                    .allocate_ui_with_layout(
                                        egui::vec2(name_width, 20.0),
                                        left,
                                        |cell| {
                                            cell.checkbox(enabled, &station.name)
                                                .on_hover_text(&station.name)
                                                .changed()
                                        },
                                    )
                                    .inner;
                                ui.add_sized(
                                    [period_width, 20.0],
                                    egui::Label::new(format!(
                                        "{}–{}",
                                        station.first(),
                                        station.last()
                                    )),
                                );
                                ui.add_sized(
                                    [missing_width, 20.0],
                                    egui::Label::new(station.missing().to_string()),
                                );
                                ui.end_row();
                            }
                        });
                });
            });
            card().show(&mut columns[1], |ui| {
                ui.set_min_size(egui::vec2(ui.available_width(), panel_height));
                ui.horizontal_wrapped(|ui| {
                    ui.strong("Период и режим");
                    let years = if self.years.is_empty() {
                        "Выбрать годы…".into()
                    } else {
                        format!("Выбрано лет: {}…", self.years.len())
                    };
                    if ui.button(years).clicked() {
                        self.year_picker = Some(self.years.clone());
                    }
                    reset = ui.button("Сбросить").clicked();
                });
                ui.horizontal_wrapped(|ui| {
                    for (label, field) in [("С года", &mut self.from), ("По год", &mut self.to)]
                    {
                        ui.vertical(|ui| {
                            let label = ui.label(label);
                            refresh |= ui
                                .add(text_input(field, "Год").desired_width(74.0))
                                .labelled_by(label.id)
                                .lost_focus();
                        });
                    }
                    let modes = [
                        (Mode::Annual, "За год"),
                        (Mode::Monthly, "По месяцам"),
                        (Mode::Winter, "Зима · дек–фев"),
                        (Mode::Summer, "Лето · июн–авг"),
                    ];
                    let previous = self.mode;
                    ui.vertical(|ui| {
                        ui.label("Показатель");
                        egui::ComboBox::from_id_salt("plot-mode")
                            .selected_text(
                                modes.iter().find(|(mode, _)| *mode == previous).unwrap().1,
                            )
                            .show_ui(ui, |ui| {
                                for (mode, name) in modes {
                                    ui.selectable_value(&mut self.mode, mode, name);
                                }
                            });
                    });
                    if previous != self.mode {
                        refresh = true;
                    }
                });
                if self.mode == Mode::Monthly {
                    ui.scope(|ui| {
                        ui.spacing_mut().interact_size.y = 20.0;
                        ui.spacing_mut().item_spacing.y = 4.0;
                        ui.horizontal_wrapped(|ui| {
                            for (name, enabled) in MONTHS.iter().zip(&mut self.months) {
                                refresh |= ui.checkbox(enabled, *name).changed();
                            }
                        });
                    });
                }
            });
        });
        if reset {
            self.reset_chart();
            refresh = true;
        }
        if refresh {
            self.clear_analysis();
            self.refresh_chart(ui.ctx());
        }
        if save_excel {
            self.save_excel(frame);
        }
        if add_graph {
            self.add_graph(ui.ctx());
        }
        self.analysis_controls(ui);
        let selection = self.segment().ok().flatten();
        let mut clicked = chart::Interaction::default();
        let mut save_png = false;
        if let Some(plot) = &self.plot {
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(&plot.title).size(20.0).strong());
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button("Весь график")
                        .on_hover_text("Восстановить исходный масштаб")
                        .clicked()
                    {
                        self.view.home(plot);
                    }
                    if ui
                        .add_enabled(self.view.has_previous(), egui::Button::new("Назад"))
                        .on_hover_text("Предыдущий вид")
                        .clicked()
                    {
                        self.view.back();
                    }
                    if ui
                        .add_enabled(self.view.has_next(), egui::Button::new("Вперёд"))
                        .on_hover_text("Следующий вид")
                        .clicked()
                    {
                        self.view.forward();
                    }
                    ui.separator();
                    if ui
                        .selectable_label(self.view.mode == Navigation::Pan, "Панорама")
                        .on_hover_text("Перетаскивайте мышью. Ctrl + колесо меняет масштаб.")
                        .clicked()
                    {
                        self.view.set_mode(Navigation::Pan);
                    }
                    if ui
                        .selectable_label(self.view.mode == Navigation::Zoom, "Масштаб")
                        .on_hover_text("Выделите прямоугольную область для приближения.")
                        .clicked()
                    {
                        self.view.set_mode(Navigation::Zoom);
                    }
                    save_png = ui.button("Сохранить PNG…").clicked();
                });
                clicked = chart::show(ui, plot, &mut self.view, &self.segments, selection);
                let legend = |ui: &mut egui::Ui| {
                    ui.horizontal_wrapped(|ui| {
                        for line in &plot.series {
                            ui.horizontal(|ui| {
                                line_swatch(ui, line.color);
                                ui.label(RichText::new(&line.label).small().color(INK));
                            });
                        }
                    })
                };
                if plot.series.len() <= 10 {
                    legend(ui);
                } else {
                    ui.collapsing(
                        format!("Легенда · {} линий", plot.series.len()),
                        |ui| {
                            legend(ui);
                        },
                    );
                }
            });
        }
        if let Some([from, to]) = clicked.segment {
            self.segment_from = from.to_string();
            self.segment_to = to.to_string();
            self.chart_message = "Отрезок выбран. Сохраните его для расчётов.".into();
        }
        if let Some(index) = clicked.remove_overlay {
            self.remove_overlay(index, ui.ctx());
        }
        if save_png {
            let result = self.render_graph().and_then(|image| image.png());
            self.chart_message = save(result, "temperatures.png", "PNG", "png", frame);
        }
        self.chart_details(ui);
        if !self.chart_message.is_empty() {
            ui.label(&self.chart_message);
        }
    }

    fn segment(&self) -> Result<Option<Interval>, String> {
        if self.segment_from.trim().is_empty() && self.segment_to.trim().is_empty() {
            return Ok(None);
        }
        let left = self.segment_from.trim().parse::<i32>();
        let right = self.segment_to.trim().parse::<i32>();
        if let (Ok(left), Ok(right)) = (left, right) {
            if left <= right {
                return Ok(Some([left, right]));
            }
        }
        Err("Укажите начало и конец отрезка в правильном порядке.".into())
    }

    fn remember_analysis(&mut self) {
        if self.undo.len() == 80 {
            self.undo.remove(0);
        }
        self.undo.push(PreviousAnalysis {
            overlays: self.overlays.clone(),
            extrema: self.extrema,
            extrema_per_series: self.extrema_per_series,
            segments: self.segments.clone(),
            selected_segment: self.selected_segment,
            bounds: [self.segment_from.clone(), self.segment_to.clone()],
        });
    }

    fn undo_analysis(&mut self, context: &egui::Context) {
        if let Some(previous) = self.undo.pop() {
            self.overlays = previous.overlays;
            self.extrema = previous.extrema;
            self.extrema_per_series = previous.extrema_per_series;
            self.segments = previous.segments;
            self.selected_segment = previous.selected_segment;
            [self.segment_from, self.segment_to] = previous.bounds;
            self.view.set_mode(Navigation::Pan);
            self.refresh_chart(context);
            self.chart_message = "Последнее действие отменено.".into();
        }
    }

    fn remove_overlay(&mut self, index: usize, context: &egui::Context) {
        if index < self.overlays.len() {
            self.remember_analysis();
            self.overlays.remove(index);
            self.refresh_chart(context);
            self.chart_message = "Линии анализа удалены.".into();
        }
    }

    fn save_segment(&mut self, recalculate: bool, context: &egui::Context) {
        let range = match self.segment() {
            Ok(Some(range)) => range,
            Ok(None) => {
                self.chart_message = "Выберите отрезок на графике или введите его границы.".into();
                return;
            }
            Err(error) => {
                self.chart_message = error;
                return;
            }
        };
        let Some(plot) = &self.plot else { return };
        if range[0] < plot.range[0] || range[1] > plot.range[1] {
            self.chart_message = "Укажите границы в пределах графика.".into();
            return;
        }
        if recalculate
            && (self.selected_segment.is_none()
                || !self
                    .overlays
                    .iter()
                    .any(|overlay| overlay.segment == self.selected_segment))
        {
            self.chart_message = "Выберите сохранённый отрезок с трендом или средней.".into();
            return;
        }
        self.remember_analysis();
        let index = if let Some(index) = self.selected_segment {
            self.segments[index] = range;
            index
        } else {
            let index = self.segments.len();
            self.segments.push(range);
            self.selected_segment = Some(index);
            index
        };
        if recalculate {
            for overlay in self
                .overlays
                .iter_mut()
                .filter(|overlay| overlay.segment == Some(index))
            {
                overlay.range = Some(range);
            }
        }
        self.view.set_mode(Navigation::Pan);
        self.refresh_chart(context);
        self.chart_message = if recalculate {
            format!("Линии отрезка {} пересчитаны.", index + 1)
        } else {
            format!("Сохранён отрезок {}.", index + 1)
        };
    }

    fn choose_analysis(&mut self, kind: OverlayKind, on_segment: bool, grouped: bool) {
        let Some(plot) = &self.plot else { return };
        let segment = if on_segment {
            let Some(index) = self.selected_segment else {
                self.chart_message = "Сначала сохраните отрезок и выберите его в списке.".into();
                return;
            };
            Some(index)
        } else {
            None
        };
        self.analysis_choice = Some(AnalysisChoice {
            kind,
            segment,
            range: segment.map(|index| self.segments[index]),
            lines: plot
                .series
                .iter()
                .map(|line| (line.key, line.label.clone(), true))
                .collect(),
            grouped,
        });
    }

    fn show_analysis_choice(&mut self, context: &egui::Context) {
        let Some(choice) = &mut self.analysis_choice else {
            return;
        };
        let mut open = true;
        let mut accept = false;
        let mut cancel = false;
        let title = if choice.kind == OverlayKind::Mean {
            "Средняя температура"
        } else {
            "Линия тренда"
        };
        egui::Window::new(title)
            .open(&mut open)
            .collapsible(false)
            .default_width(420.0)
            .show(context, |ui| {
                ui.label("Выберите линии для расчёта.");
                ui.horizontal(|ui| {
                    if ui.button("Все").clicked() {
                        for (_, _, yes) in &mut choice.lines {
                            *yes = true;
                        }
                    }
                    if ui.button("Снять выбор").clicked() {
                        for (_, _, yes) in &mut choice.lines {
                            *yes = false;
                        }
                    }
                });
                ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
                    for (_, label, yes) in &mut choice.lines {
                        ui.checkbox(yes, &*label);
                    }
                });
                ui.checkbox(&mut choice.grouped, "Усреднить выбранные линии как группу");
                ui.horizontal(|ui| {
                    accept = ui
                        .add_enabled(
                            choice.lines.iter().any(|(_, _, yes)| *yes),
                            primary("Добавить"),
                        )
                        .clicked();
                    cancel = ui.button("Отмена").clicked();
                });
            });
        if accept {
            if self.overlays.len() >= 50 {
                self.chart_message = "Достигнут предел линий анализа. Удалите лишние линии.".into();
                self.analysis_choice = None;
                return;
            }
            let choice = self.analysis_choice.take().unwrap();
            self.remember_analysis();
            self.overlays.push(Overlay {
                kind: choice.kind,
                segment: choice.segment,
                range: choice.range,
                series: choice
                    .lines
                    .into_iter()
                    .filter_map(|(id, _, yes)| yes.then_some(id))
                    .collect(),
                grouped: choice.grouped,
            });
            self.refresh_chart(context);
            if self.plot.as_ref().is_some_and(|plot| {
                !plot
                    .overlays
                    .iter()
                    .any(|line| line.overlay == self.overlays.len() - 1)
            }) {
                self.chart_message =
                    "Для расчёта на этом интервале недостаточно наблюдений.".into();
            }
        } else if cancel || !open {
            self.analysis_choice = None;
        }
    }

    fn show_year_picker(&mut self, context: &egui::Context) {
        let Some(years) = &mut self.year_picker else {
            return;
        };
        let Some(data) = &self.dataset else { return };
        let first = data
            .stations
            .iter()
            .map(|s| s.first())
            .min()
            .unwrap_or(1900);
        let last = data
            .stations
            .iter()
            .map(|s| s.last())
            .max()
            .unwrap_or(first);
        let mut open = true;
        let mut accept = false;
        let mut cancel = false;
        egui::Window::new("Годы наблюдений")
            .open(&mut open)
            .collapsible(false)
            .default_width(570.0)
            .show(context, |ui| {
                ui.label("Можно отмечать отдельные годы. Пустой выбор включает все годы.");
                if ui.button("Снять выбор").clicked() {
                    years.clear();
                }
                ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for year in (first..=last).rev() {
                            let index = years.binary_search(&year);
                            let mut marked = index.is_ok();
                            if ui.checkbox(&mut marked, year.to_string()).changed() {
                                match index {
                                    Ok(index) => {
                                        years.remove(index);
                                    }
                                    Err(index) => years.insert(index, year),
                                }
                            }
                        }
                    });
                });
                ui.horizontal(|ui| {
                    accept = ui.add(primary("Применить")).clicked();
                    cancel = ui.button("Отмена").clicked();
                });
            });
        if accept {
            let selected = self.year_picker.take().unwrap();
            if self.years != selected {
                self.years = selected;
                self.clear_analysis();
                self.refresh_chart(context);
            }
        } else if cancel || !open {
            self.year_picker = None;
        }
    }

    fn analysis_controls(&mut self, ui: &mut egui::Ui) {
        let has_plot = self.plot.is_some();
        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add_enabled_ui(has_plot, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.strong("Анализ");
                    ui.menu_button("Тренд", |ui| {
                        for (label, segment, grouped) in [
                            ("За весь период", false, false),
                            ("На отрезке", true, false),
                            ("Общий тренд", false, true),
                        ] {
                            if ui.button(label).clicked() {
                                self.choose_analysis(OverlayKind::Trend, segment, grouped);
                                ui.close_menu();
                            }
                        }
                        if ui.button("Обновить линии на отрезке").clicked() {
                            self.save_segment(true, ui.ctx());
                            ui.close_menu();
                        }
                    });
                    ui.menu_button("Среднее", |ui| {
                        for (label, segment) in [("За весь период", false), ("На отрезке", true)]
                        {
                            if ui.button(label).clicked() {
                                self.choose_analysis(OverlayKind::Mean, segment, false);
                                ui.close_menu();
                            }
                        }
                    });
                    ui.menu_button("Экстремумы", |ui| {
                        for (i, label) in [
                            "Скрыть",
                            "3 максимума и минимума",
                            "3 минимума",
                            "3 максимума",
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            if ui.selectable_label(self.extrema == i, label).clicked()
                                && self.extrema != i
                            {
                                self.remember_analysis();
                                self.extrema = i;
                                self.refresh_chart(ui.ctx());
                            }
                        }
                        let mut per_series = self.extrema_per_series;
                        if ui
                            .checkbox(&mut per_series, "Отдельно по каждой линии")
                            .changed()
                        {
                            self.remember_analysis();
                            self.extrema_per_series = per_series;
                            self.refresh_chart(ui.ctx());
                        }
                    });
                    if ui
                        .add_enabled(
                            !self.undo.is_empty(),
                            egui::Button::new("Отменить действие"),
                        )
                        .clicked()
                    {
                        self.undo_analysis(ui.ctx());
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.strong("Отрезки");
                    if ui.button("Новый").clicked() {
                        self.clear_segment();
                        self.view.set_mode(Navigation::Segment);
                    }
                    if ui
                        .selectable_label(
                            self.view.mode == Navigation::Segment,
                            "Выделить на графике",
                        )
                        .clicked()
                    {
                        let mode = if self.view.mode == Navigation::Segment {
                            Navigation::Pan
                        } else {
                            Navigation::Segment
                        };
                        self.view.set_mode(mode);
                    }
                    ui.add(text_input(&mut self.segment_from, "Начало").desired_width(68.0));
                    ui.add(text_input(&mut self.segment_to, "Конец").desired_width(68.0));
                    if ui.button("Сохранить отрезок").clicked() {
                        self.save_segment(false, ui.ctx());
                    }
                    let name = self.selected_segment.map_or_else(
                        || "Сохранённые отрезки".into(),
                        |index| {
                            let [from, to] = self.segments[index];
                            format!("Отрезок {} · {from}–{to}", index + 1)
                        },
                    );
                    egui::ComboBox::from_id_salt("segments")
                        .selected_text(name)
                        .show_ui(ui, |ui| {
                            for (index, &[from, to]) in self.segments.iter().enumerate() {
                                if ui
                                    .selectable_label(
                                        self.selected_segment == Some(index),
                                        format!("{} · {from}–{to}", index + 1),
                                    )
                                    .clicked()
                                {
                                    self.selected_segment = Some(index);
                                    self.segment_from = from.to_string();
                                    self.segment_to = to.to_string();
                                }
                            }
                        });
                    if ui.button("Очистить выбор").clicked() {
                        self.clear_segment();
                    }
                });
                if self.view.mode == Navigation::Segment {
                    ui.label(
                        RichText::new("Протяните мышь по графику, чтобы задать границы.")
                            .small()
                            .color(SECONDARY),
                    );
                }
            });
        });
    }

    fn chart_details(&mut self, ui: &mut egui::Ui) {
        let Some(plot) = &self.plot else { return };
        if plot.overlays.is_empty() && plot.extrema.is_empty() {
            return;
        }
        let mut remove = None;
        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.collapsing("Линии и экстремумы", |ui| {
                let mut previous = None;
                for line in &plot.overlays {
                    ui.horizontal_wrapped(|ui| {
                        line_swatch(ui, line.color);
                        ui.label(&line.label);
                        if previous != Some(line.overlay) && ui.small_button("Удалить").clicked()
                        {
                            remove = Some(line.overlay);
                        }
                    });
                    previous = Some(line.overlay);
                }
                let mut previous = None;
                for mark in &plot.extrema {
                    if previous != Some(mark.interval) {
                        ui.separator();
                        let label = mark.interval.map_or_else(
                            || "Экстремумы за весь период".into(),
                            |[left, right]| {
                                format!(
                                    "Экстремумы · {}–{}",
                                    chart::period(plot, left),
                                    chart::period(plot, right)
                                )
                            },
                        );
                        ui.strong(label);
                        previous = Some(mark.interval);
                    }
                    ui.label(format!(
                        "{} · {} · {} · {:.2} °C",
                        mark.label,
                        if mark.maximum {
                            "максимум"
                        } else {
                            "минимум"
                        },
                        chart::period(plot, mark.point.0),
                        mark.point.1
                    ));
                }
            });
        });
        if let Some(index) = remove {
            self.remove_overlay(index, ui.ctx());
        }
    }

    fn render_graph(&self) -> Result<chart::ChartImage, String> {
        let plot = self.plot.as_ref().ok_or("Сначала постройте график.")?;
        chart::render(plot, self.view.bounds, &self.segments)
    }

    fn add_graph(&mut self, context: &egui::Context) {
        let Some(plot) = &self.plot else { return };
        let result = self.render_graph().and_then(|image| {
            let png = image.png()?;
            Ok((png, image.preview()))
        });
        match result {
            Ok((bytes, preview)) => {
                let title = format!("{} · {}", plot.title, self.dataset.as_ref().unwrap().region);
                self.figures.push(SavedFigure {
                    title,
                    preview: context.load_texture("report-figure", preview, TextureOptions::LINEAR),
                    png: STANDARD.encode(bytes),
                });
                self.chart_message = format!("Добавлен рисунок {}.", self.figures.len());
            }
            Err(error) => self.chart_message = error,
        }
    }

    fn save_excel(&mut self, frame: Option<&eframe::Frame>) {
        let Some(data) = &self.dataset else { return };
        let result = data.selected(&self.selected_ids()).and_then(|stations| {
            export::excel(
                &stations,
                &self.fields.student,
                &self.fields.group,
                &data.region,
            )
        });
        self.chart_message = save(result, "temperatures.xlsx", "Excel", "xlsx", frame);
    }

    fn report(&self) -> Report<'_> {
        let fields = &self.fields;
        Report {
            stations: self.selected_ids(),
            student: &fields.student,
            group: &fields.group,
            number: &fields.number,
            title: &fields.title,
            goal: &fields.goal,
            theory: &fields.theory,
            results: &fields.results,
            conclusions: &fields.conclusion,
            answers: &fields.answers,
            graphs: self
                .figures
                .iter()
                .map(|f| Figure {
                    title: &f.title,
                    png: &f.png,
                })
                .collect(),
        }
    }

    fn show_report(&mut self, ui: &mut egui::Ui, frame: Option<&eframe::Frame>) {
        page_heading(
            ui,
            "Оформление отчёта",
            "Заполните все поля и ответьте на контрольные вопросы. Минимальный объём указан с пробелами.",
        );
        form_card(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    let label = ui.strong("Номер работы");
                    ui.add(text_input(&mut self.fields.number, "Например, 1").desired_width(136.0))
                        .labelled_by(label.id);
                });
                ui.vertical(|ui| {
                    let label = ui.strong("Название работы");
                    ui.add(
                        text_input(&mut self.fields.title, "Тема лабораторной работы")
                            .desired_width(f32::INFINITY),
                    )
                    .labelled_by(label.id);
                });
            });
        });
        report_field(
            ui,
            "Цель работы",
            &mut self.fields.goal,
            "Что нужно сравнить или определить?",
            4,
            export::GOAL_MIN,
        );
        report_field(
            ui,
            "Теоретическая часть",
            &mut self.fields.theory,
            "Какие методы и показатели использованы?",
            7,
            export::THEORY_MIN,
        );
        report_field(
            ui,
            "Результаты",
            &mut self.fields.results,
            "Что показали графики и расчёты?",
            6,
            0,
        );
        report_field(
            ui,
            "Выводы",
            &mut self.fields.conclusion,
            "Какие выводы следуют из результатов?",
            5,
            export::CONCLUSION_MIN,
        );
        form_card(ui, |ui| {
            ui.strong("Рисунки");
            if self.figures.is_empty() {
                ui.label(
                    RichText::new("Добавьте график со вкладки «Станция и график».")
                        .color(SECONDARY),
                );
            }
            let mut remove = None;
            for (index, figure) in self.figures.iter_mut().enumerate() {
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("Рисунок {}", index + 1));
                    ui.add(text_input(&mut figure.title, "Подпись к рисунку").desired_width(390.0));
                    if ui.button("Ссылка в результаты").clicked() {
                        use std::fmt::Write as _;
                        let _ = writeln!(self.fields.results, " (см. рис. {}):", index + 1);
                    }
                    if ui.button("Удалить").clicked() {
                        remove = Some(index);
                    }
                });
                ui.image((figure.preview.id(), egui::vec2(320.0, 109.0)));
            }
            if let Some(index) = remove {
                self.figures.remove(index);
                for field in [
                    &mut self.fields.goal,
                    &mut self.fields.theory,
                    &mut self.fields.results,
                    &mut self.fields.conclusion,
                ] {
                    *field = export::REFERENCE
                        .replace_all(field, |found: &regex::Captures| {
                            match found[1].parse::<usize>() {
                                Ok(number) if number == index + 1 => String::new(),
                                Ok(number) if number > index + 1 => {
                                    format!("(см. рис. {}):", number - 1)
                                }
                                _ => found[0].to_owned(),
                            }
                        })
                        .into_owned();
                }
            }
        });
        form_card(ui, |ui| {
            if self.pdf_button(ui).clicked() {
                if let Some(data) = &self.dataset {
                    self.report_message = save(
                        export::pdf(self.report(), data, &self.questions),
                        "climate-report.pdf",
                        "PDF",
                        "pdf",
                        frame,
                    );
                }
            }
            if !self.report_message.is_empty() {
                ui.label(&self.report_message);
            }
        });
    }

    fn pdf_button(&mut self, ui: &mut egui::Ui) -> egui::Response {
        let status = self
            .report()
            .validate(self.dataset.as_ref(), &self.questions);
        if let Err(message) = &status {
            self.report_message.clear();
            ui.strong("Что осталось для создания отчёта");
            ui.label(RichText::new(message).color(SECONDARY));
        }
        ui.add_enabled(status.is_ok(), primary("Создать отчёт"))
    }

    fn show_questions(&mut self, ui: &mut egui::Ui) {
        page_heading(
            ui,
            "Контрольные вопросы",
            "Ответы войдут в PDF после выводов.",
        );
        for (question, answer) in self.questions.iter().zip(&mut self.fields.answers) {
            form_card(ui, |ui| {
                let label = ui.strong(question);
                ui.add(text_area(answer, 3, "Введите ответ"))
                    .labelled_by(label.id);
            });
        }
    }

    fn open_material(&mut self, context: &egui::Context, theory: bool) {
        let (name, filename, docx, contents) = if theory {
            (
                "Теория",
                "theory.docx",
                include_bytes!("../assets/theory.docx").as_slice(),
                include_str!("../assets/theory.json"),
            )
        } else {
            (
                "Задание",
                "assignment.docx",
                include_bytes!("../assets/assignment.docx").as_slice(),
                include_str!("../assets/assignment.json"),
            )
        };
        let blocks: Vec<MaterialBlock> = serde_json::from_str(contents).expect("bundled material");
        let blocks = blocks
            .into_iter()
            .map(|block| {
                let mut parts = Vec::new();
                let mut text = String::new();
                for event in block.events {
                    match event {
                        MaterialEvent::Text { text: fragment } => text.push_str(&fragment),
                        MaterialEvent::Image { image } => {
                            if !text.is_empty() {
                                parts.push(MaterialPart::Text(std::mem::take(&mut text)));
                            }
                            if let Ok(bytes) = STANDARD.decode(image) {
                                if let Ok(image) = image::load_from_memory(&bytes) {
                                    let pixels = image.to_rgba8();
                                    let image = egui::ColorImage::from_rgba_unmultiplied(
                                        [pixels.width() as usize, pixels.height() as usize],
                                        pixels.as_raw(),
                                    );
                                    parts.push(MaterialPart::Image(context.load_texture(
                                        "material",
                                        image,
                                        TextureOptions::LINEAR,
                                    )));
                                }
                            }
                        }
                    }
                }
                if !text.is_empty() {
                    parts.push(MaterialPart::Text(text));
                }
                (block.heading, parts)
            })
            .collect();
        self.material = Some(Material {
            name,
            filename,
            docx,
            blocks,
        });
    }

    fn show_material(&mut self, context: &egui::Context, frame: Option<&eframe::Frame>) {
        let Some(material) = &self.material else {
            return;
        };
        let mut open = true;
        egui::Window::new(material.name)
            .open(&mut open)
            .default_width(760.0)
            .default_height(590.0)
            .collapsible(false)
            .show(context, |ui| {
                if ui.button("Сохранить оригинал DOCX").clicked() {
                    self.setup_message = save(
                        Ok(material.docx.to_vec()),
                        material.filename,
                        "DOCX",
                        "docx",
                        frame,
                    );
                }
                ScrollArea::vertical().show(ui, |ui| {
                    for (heading, parts) in &material.blocks {
                        for part in parts {
                            match part {
                                MaterialPart::Text(text) => {
                                    if *heading {
                                        ui.strong(text);
                                    } else {
                                        ui.label(text);
                                    }
                                }
                                MaterialPart::Image(texture) => {
                                    let size = texture.size_vec2();
                                    ui.image((
                                        texture.id(),
                                        size * (ui.available_width() / size.x).min(1.0),
                                    ));
                                }
                            }
                        }
                        ui.add_space(6.0);
                    }
                });
            });
        if !open {
            self.material = None;
        }
    }
}

impl eframe::App for Lab {
    fn update(&mut self, context: &egui::Context, frame: &mut eframe::Frame) {
        self.draw(context, Some(frame));
    }
}

impl Lab {
    fn draw(&mut self, context: &egui::Context, frame: Option<&eframe::Frame>) {
        self.poll_job(context);
        egui::TopBottomPanel::top("navigation")
            .frame(
                egui::Frame::new()
                    .fill(PAPER)
                    .inner_margin(egui::Margin::symmetric(20, 10)),
            )
            .show(context, |ui| {
                let wide = ui.available_width() >= 930.0;
                ui.horizontal_wrapped(|ui| {
                    for (tab, label) in [
                        (Tab::Setup, "Данные лабораторной"),
                        (Tab::Chart, "Станция и график"),
                        (Tab::Report, "Оформление отчёта"),
                        (Tab::Questions, "Контрольные вопросы"),
                    ] {
                        if ui
                            .add_enabled(
                                tab != Tab::Chart || self.dataset.is_some(),
                                egui::Button::new(label).selected(self.tab == tab),
                            )
                            .clicked()
                        {
                            self.tab = tab;
                        }
                    }
                    if wide {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Теория").clicked() {
                                self.open_material(context, true);
                            }
                            if ui.button("Задание").clicked() {
                                self.open_material(context, false);
                            }
                        });
                    } else {
                        if ui.button("Задание").clicked() {
                            self.open_material(context, false);
                        }
                        if ui.button("Теория").clicked() {
                            self.open_material(context, true);
                        }
                    }
                });
            });
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(BACKGROUND)
                    .inner_margin(egui::Margin::symmetric(24, 18)),
            )
            .show(context, |ui| {
                ScrollArea::vertical()
                    .id_salt(self.tab as u8)
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self.tab {
                        Tab::Setup => centered_page(ui, 850.0, |ui| self.show_setup(ui)),
                        Tab::Chart => self.show_chart(ui, frame),
                        Tab::Report => centered_page(ui, 1080.0, |ui| self.show_report(ui, frame)),
                        Tab::Questions => centered_page(ui, 1000.0, |ui| self.show_questions(ui)),
                    });
            });
        self.show_picker(context);
        self.show_saved_choices(context);
        self.show_material(context, frame);
        if self.tab == Tab::Chart {
            self.show_year_picker(context);
            self.show_analysis_choice(context);
        }
    }
}

fn primary(label: &str) -> egui::Button<'_> {
    egui::Button::new(RichText::new(label).color(PAPER).strong()).fill(ACCENT)
}

fn picker_footer(ui: &mut egui::Ui, label: &str, enabled: bool) -> PickerAction {
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), ui.spacing().interact_size.y),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            let accept = ui.add_enabled(enabled, primary(label)).clicked();
            let cancel = ui.button("Отмена").clicked();
            if accept {
                PickerAction::Confirm
            } else if cancel {
                PickerAction::Close
            } else {
                PickerAction::Stay
            }
        },
    )
    .inner
}

fn line_swatch(ui: &mut egui::Ui, color: &str) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(17.0, 12.0), egui::Sense::hover());
    let y = rect.center().y;
    ui.painter().line_segment(
        [egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)],
        Stroke::new(2.0_f32, chart::swatch(color)),
    );
}

fn card() -> egui::Frame {
    egui::Frame::new()
        .fill(PAPER)
        .stroke(Stroke::new(1.0_f32, CARD_BORDER))
        .inner_margin(13)
        .corner_radius(10)
}

fn centered_page(ui: &mut egui::Ui, max_width: f32, render: impl FnOnce(&mut egui::Ui)) {
    let width = ui.available_width().min(max_width);
    ui.vertical_centered(|ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(width, 0.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_width(width);
                render(ui);
            },
        );
    });
}

fn page_heading(ui: &mut egui::Ui, title: &str, description: &str) {
    ui.heading(RichText::new(title).strong());
    ui.label(RichText::new(description).color(SECONDARY));
    ui.add_space(5.0);
}

fn form_card(ui: &mut egui::Ui, render: impl FnOnce(&mut egui::Ui)) {
    card().inner_margin(18).show(ui, |ui| {
        ui.set_width(ui.available_width());
        render(ui);
    });
}

fn text_input<'a>(text: &'a mut dyn egui::TextBuffer, hint: &str) -> TextEdit<'a> {
    TextEdit::singleline(text)
        .hint_text(RichText::new(hint).color(SECONDARY))
        .margin(egui::Margin::symmetric(10, 7))
}

fn text_area<'a>(text: &'a mut String, rows: usize, hint: &str) -> TextEdit<'a> {
    TextEdit::multiline(text)
        .hint_text(RichText::new(hint).color(SECONDARY))
        .desired_rows(rows)
        .desired_width(f32::INFINITY)
        .margin(egui::Margin::symmetric(10, 8))
}

fn report_field(
    ui: &mut egui::Ui,
    name: &str,
    text: &mut String,
    hint: &str,
    rows: usize,
    minimum: usize,
) {
    form_card(ui, |ui| {
        let label = ui
            .horizontal_wrapped(|ui| {
                let label = ui.strong(name);
                if minimum > 0 {
                    let count = export::char_count(text);
                    let color = if count < minimum {
                        SECONDARY
                    } else {
                        Color32::from_rgb(25, 115, 77)
                    };
                    ui.label(RichText::new(format!("{count}/{minimum}")).small().color(color));
                }
                label
            })
            .inner;
        if ui
            .add(text_area(text, rows, hint))
            .labelled_by(label.id)
            .changed()
        {
            ui.ctx().request_repaint();
        }
    });
}

fn save(
    result: Result<Vec<u8>, String>,
    file: &str,
    label: &str,
    extension: &str,
    frame: Option<&eframe::Frame>,
) -> String {
    match result {
        Err(error) => error,
        Ok(bytes) => {
            let mut dialog = rfd::FileDialog::new()
                .set_title(format!("Сохранить {label}"))
                .set_file_name(file)
                .add_filter(label, &[extension]);
            if let Some(frame) = frame {
                dialog = dialog.set_parent(frame);
            }
            let Some(path) = dialog.save_file() else {
                return String::new();
            };
            match std::fs::write(&path, bytes) {
                Ok(()) => format!("Сохранено в {}", path.display()),
                Err(error) => format!("Не удалось сохранить файл: {error}"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pdf_button_tracks_edits_in_both_tabs() {
        let ctx = egui::Context::default();
        let mut lab = Lab::from_context(&ctx);
        let enabled = |app: &mut Lab| {
            let mut active = false;
            let _ = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    active = app.pdf_button(ui).enabled();
                });
            });
            active
        };
        assert!(!enabled(&mut lab));
        lab.use_data(&ctx, serde_json::from_str(SAVED_DATASETS[0]).unwrap());
        lab.add_graph(&ctx);
        lab.fields = Fields {
            student: "Студент".into(),
            group: "Группа".into(),
            number: "7".into(),
            title: "Климат".into(),
            goal: "ц".repeat(export::GOAL_MIN),
            theory: "т".repeat(export::THEORY_MIN - 1),
            results: "Температура растёт (см. рис. 1):".into(),
            conclusion: "в".repeat(export::CONCLUSION_MIN),
            answers: vec!["Ответ".into(); lab.questions.len()],
        };
        assert!(!enabled(&mut lab));
        lab.fields.theory.push('я');
        assert!(enabled(&mut lab));
        lab.fields.answers[0].clear();
        assert!(!enabled(&mut lab));
        lab.fields.answers[0].push_str("Ответ");
        assert!(enabled(&mut lab));
        lab.fields.results.clear();
        assert!(!enabled(&mut lab));
    }
}
