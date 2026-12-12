use crate::climate::{Dataset, Station, MONTHS};
use base64::{engine::general_purpose::STANDARD, Engine};
use genpdf::{elements, fonts, style, Alignment, Element};
use image::{DynamicImage, GenericImageView, ImageFormat};
use regex::Regex;
use rust_xlsxwriter::{Format, Workbook};
use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

pub fn excel(
    stations: &[&Station],
    student: &str,
    group: &str,
    region: &str,
) -> Result<Vec<u8>, String> {
    const HEADER_ROW: u32 = 8;
    let mut workbook = Workbook::new();
    let heading = Format::new().set_bold().set_background_color("#DDEBF7");
    let temperature = Format::new().set_num_format("0.00");
    let mut names = HashSet::new();
    for station in stations {
        let worksheet = workbook.add_worksheet();
        let base: String = station
            .name
            .chars()
            .map(|character| {
                if "\\/*?:[]".contains(character) || character.is_control() {
                    ' '
                } else {
                    character
                }
            })
            .collect();
        let base = base.trim_matches(|c: char| c.is_whitespace() || c == '\'');
        let base = if base.is_empty() || base.eq_ignore_ascii_case("history") {
            "Станция"
        } else {
            base
        };
        let mut name: String = base.chars().take(31).collect();
        let mut index = 2;
        while !names.insert(name.to_lowercase()) {
            let suffix = format!(" ({index})");
            let short: String = base.chars().take(31 - suffix.len()).collect();
            name = format!("{short}{suffix}");
            index += 1;
        }
        worksheet.set_name(name).map_err(|e| e.to_string())?;
        worksheet
            .set_column_width(0, 24)
            .map_err(|e| e.to_string())?;
        let period = format!("{}–{}", station.first(), station.last());
        for (index, (label, value)) in [
            ("ФИО", student.trim()),
            ("Группа", group.trim()),
            ("Страна / регион", region),
            ("Метеостанция", &station.name),
            ("Период", &period),
            ("Широта", &station.latitude),
            ("Долгота", &station.longitude),
        ]
        .into_iter()
        .enumerate()
        {
            worksheet
                .write_string(index as u32, 0, label)
                .map_err(|e| e.to_string())?;
            worksheet
                .write_string(index as u32, 1, value)
                .map_err(|e| e.to_string())?;
        }
        for (index, label) in std::iter::once("Год").chain(MONTHS).enumerate() {
            worksheet
                .write_string_with_format(HEADER_ROW, index as u16, label, &heading)
                .map_err(|e| e.to_string())?;
        }
        for (index, (&year, values)) in station.monthly.iter().enumerate() {
            let row = index as u32 + HEADER_ROW + 1;
            worksheet
                .write_number(row, 0, f64::from(year))
                .map_err(|e| e.to_string())?;
            for (column, value) in values.iter().enumerate() {
                if let Some(value) = value {
                    worksheet
                        .write_number_with_format(row, column as u16 + 1, *value, &temperature)
                        .map_err(|e| e.to_string())?;
                }
            }
        }
        worksheet
            .set_freeze_panes(HEADER_ROW + 1, 1)
            .map_err(|e| e.to_string())?;
        worksheet
            .autofilter(
                HEADER_ROW,
                0,
                HEADER_ROW + station.monthly.len() as u32,
                MONTHS.len() as u16,
            )
            .map_err(|e| e.to_string())?;
    }
    workbook.save_to_buffer().map_err(|e| e.to_string())
}

pub const GOAL_MIN: usize = 150;
pub const THEORY_MIN: usize = 1000;
pub const CONCLUSION_MIN: usize = 300;
pub static REFERENCE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\(см\.\s*рис\.\s*(\d+)(?:\s*:\s*\)|\s*\)\s*:)").unwrap());

pub fn char_count(value: &str) -> usize {
    value.trim().chars().count()
}

pub struct Report<'a> {
    pub stations: Vec<usize>,
    pub student: &'a str,
    pub group: &'a str,
    pub number: &'a str,
    pub title: &'a str,
    pub goal: &'a str,
    pub theory: &'a str,
    pub results: &'a str,
    pub conclusions: &'a str,
    pub answers: &'a [String],
    pub graphs: Vec<Figure<'a>>,
}

pub struct Figure<'a> {
    pub title: &'a str,
    pub png: &'a str,
}

impl Report<'_> {
    pub fn validate(&self, dataset: Option<&Dataset>, questions: &[String]) -> Result<(), String> {
        let mut problems = Vec::new();
        if let Some(data) = dataset {
            if let Err(message) = data.selected(&self.stations) {
                problems.push(message);
            }
        } else {
            problems.push("Загрузите данные станций.".into());
        }
        let results = REFERENCE.replace_all(self.results, "");
        let missing = [
            (self.student, "ФИО"),
            (self.group, "Группа"),
            (self.number, "Номер работы"),
            (self.title, "Название работы"),
            (results.as_ref(), "Результаты"),
        ]
        .into_iter()
        .filter_map(|(value, label)| value.trim().is_empty().then_some(label))
        .collect::<Vec<_>>();
        if !missing.is_empty() {
            problems.push(format!("Заполните поля «{}».", missing.join("», «")));
        }
        for (value, label, minimum) in [
            (self.goal, "Цель работы", GOAL_MIN),
            (self.theory, "Теоретическая часть", THEORY_MIN),
            (self.conclusions, "Выводы", CONCLUSION_MIN),
        ] {
            let length = char_count(value);
            if length < minimum {
                problems.push(format!("«{label}» — {length}/{minimum}"));
            }
        }
        let unanswered = (0..questions.len())
            .filter(|&i| self.answers.get(i).is_none_or(|a| a.trim().is_empty()))
            .map(|i| (i + 1).to_string())
            .collect::<Vec<_>>();
        if !unanswered.is_empty() {
            problems.push(format!("Заполните ответы № {}.", unanswered.join(", ")));
        }
        if self.graphs.is_empty() {
            problems.push("Добавьте график со вкладки «Станция и график».".into());
        } else if self.graphs.len() > 25 {
            problems.push("В отчёт можно включить до 25 графиков.".into());
        }
        if let Some(i) = self.graphs.iter().position(|g| g.title.trim().is_empty()) {
            problems.push(format!("Укажите подпись к рисунку {}.", i + 1));
        }
        let mut references = BTreeSet::new();
        for section in [self.goal, self.theory, self.results, self.conclusions] {
            references.extend(
                REFERENCE
                    .captures_iter(section)
                    .map(|p| p[1].parse::<usize>().unwrap_or(0)),
            );
        }
        let available: BTreeSet<_> = (1..=self.graphs.len()).collect();
        for (set, label) in [
            (references.difference(&available), "Отсутствуют рисунки №"),
            (
                available.difference(&references),
                "Добавьте ссылки на рисунки №",
            ),
        ] {
            let numbers = set.map(usize::to_string).collect::<Vec<_>>();
            if !numbers.is_empty() {
                problems.push(format!("{label} {}", numbers.join(", ")));
            }
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(problems.join("\n"))
        }
    }
}

fn font_family() -> Result<fonts::FontFamily<fonts::FontData>, String> {
    let windows = std::env::var_os("WINDIR").map(|dir| PathBuf::from(dir).join("Fonts"));
    let mut candidates: Vec<(PathBuf, [&str; 4])> = Vec::new();
    if let Some(path) = windows {
        candidates.push((
            path,
            ["times.ttf", "timesbd.ttf", "timesi.ttf", "timesbi.ttf"],
        ));
    }
    for path in ["/System/Library/Fonts/Supplemental", "/Library/Fonts"] {
        candidates.push((
            PathBuf::from(path),
            [
                "Times New Roman.ttf",
                "Times New Roman Bold.ttf",
                "Times New Roman Italic.ttf",
                "Times New Roman Bold Italic.ttf",
            ],
        ));
    }
    for path in [
        "/usr/share/fonts/truetype/liberation2",
        "/usr/share/fonts/truetype/liberation",
        "/usr/share/fonts/TTF",
    ] {
        candidates.push((
            PathBuf::from(path),
            [
                "LiberationSerif-Regular.ttf",
                "LiberationSerif-Bold.ttf",
                "LiberationSerif-Italic.ttf",
                "LiberationSerif-BoldItalic.ttf",
            ],
        ));
    }
    for (directory, names) in candidates {
        let read = |name| read_font(&directory.join(name));
        if let (Ok(regular), Ok(bold), Ok(italic), Ok(bold_italic)) = (
            read(names[0]),
            read(names[1]),
            read(names[2]),
            read(names[3]),
        ) {
            return Ok(fonts::FontFamily {
                regular,
                bold,
                italic,
                bold_italic,
            });
        }
    }
    Err("Для PDF требуется Times New Roman или установленный Liberation Serif (пакет fonts-liberation в Debian, ttf-liberation в Arch).".into())
}

fn read_font(path: &Path) -> Result<fonts::FontData, genpdf::error::Error> {
    fonts::FontData::load(path, None)
}

#[derive(Default)]
struct Pages {
    number: usize,
}

impl genpdf::PageDecorator for Pages {
    fn decorate_page<'a>(
        &mut self,
        context: &genpdf::Context,
        mut area: genpdf::render::Area<'a>,
        style: style::Style,
    ) -> Result<genpdf::render::Area<'a>, genpdf::error::Error> {
        self.number += 1;
        if self.number > 1 {
            let mut footer = area.clone();
            footer.add_margins(genpdf::Margins::trbl(279, 15, 5, 15));
            elements::Paragraph::new(self.number.to_string())
                .aligned(Alignment::Center)
                .styled(style::Style::new().with_font_size(12))
                .render(context, footer, style)?;
        }
        area.add_margins(genpdf::Margins::trbl(20, 15, 20, 30));
        Ok(area)
    }
}

pub fn pdf(report: Report<'_>, dataset: &Dataset, questions: &[String]) -> Result<Vec<u8>, String> {
    report.validate(Some(dataset), questions)?;
    let stations = dataset.selected(&report.stations)?;
    let mut document = genpdf::Document::new(font_family()?);
    document.set_title(report.title.trim());
    document.set_font_size(14);
    document.set_line_spacing(1.5);
    document.set_paper_size(genpdf::PaperSize::A4);
    document.set_page_decorator(Pages::default());

    document.push(elements::Break::new(5));
    document.push(
        elements::Paragraph::new("ОТЧЁТ")
            .aligned(Alignment::Center)
            .styled(style::Effect::Bold),
    );
    document.push(
        elements::Paragraph::new(format!(
            "о выполнении лабораторной работы № {}",
            report.number.trim()
        ))
        .aligned(Alignment::Center),
    );
    document.push(elements::Break::new(1));
    document.push(
        elements::Paragraph::new(report.title.trim())
            .aligned(Alignment::Center)
            .styled(style::Effect::Bold),
    );
    document.push(elements::Break::new(2));
    document.push(
        elements::Paragraph::new(format!("Страна / регион: {}", dataset.region))
            .aligned(Alignment::Center),
    );
    let station_text = stations
        .iter()
        .map(|station| {
            format!(
                "{} ({}–{} гг.)",
                station.name,
                station.first(),
                station.last()
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    document.push(elements::Paragraph::new(station_text).aligned(Alignment::Center));
    document.push(elements::Break::new(3));
    document.push(
        elements::Paragraph::new(format!("ФИО: {}", report.student.trim()))
            .aligned(Alignment::Right),
    );
    document.push(
        elements::Paragraph::new(format!("Группа: {}", report.group.trim()))
            .aligned(Alignment::Right),
    );

    let mut number_by_id = vec![None; report.graphs.len()];
    let mut next = 1;
    for (title, section) in [
        ("1 Цель работы", &report.goal),
        ("2 Теоретическая часть", &report.theory),
        ("3 Результаты", &report.results),
        ("4 Выводы", &report.conclusions),
    ] {
        chapter(&mut document, title);
        for paragraph in section.trim().split("\n\n") {
            let mut pending = Vec::new();
            let rewritten = REFERENCE.replace_all(paragraph, |found: &regex::Captures| {
                let id = found[1].parse::<usize>().expect("validated figure number") - 1;
                let number = *number_by_id[id].get_or_insert_with(|| {
                    let number = next;
                    next += 1;
                    pending.push((id, number));
                    number
                });
                format!("(см. рисунок {number})")
            });
            for line in rewritten.lines().filter(|line| !line.trim().is_empty()) {
                paragraph_text(&mut document, line);
            }
            for (id, number) in pending {
                insert_figure(&mut document, &report.graphs[id], number)?;
            }
        }
    }
    chapter(&mut document, "5 Контрольные вопросы");
    for (question, answer) in questions.iter().zip(report.answers) {
        paragraph_text(&mut document, question);
        for (index, line) in answer.trim().lines().enumerate() {
            let line = if index == 0 {
                format!("Ответ: {line}")
            } else {
                line.to_owned()
            };
            paragraph_text(&mut document, &line);
        }
        document.push(elements::Break::new(0.35));
    }
    let mut data = Vec::new();
    document
        .render(&mut data)
        .map_err(|error| error.to_string())?;
    compress_pdf(&data)
}

// printpdf leaves images uncompressed in debug builds and embeds raw fonts.
// Flate compression preserves every pixel and skips already encoded streams.
fn compress_pdf(data: &[u8]) -> Result<Vec<u8>, String> {
    let mut pdf = lopdf::Document::load_mem(data).map_err(|e| e.to_string())?;
    pdf.compress();
    let mut output = Vec::new();
    pdf.save_to(&mut output).map_err(|e| e.to_string())?;
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_requires_complete_fields_and_references() {
        let dataset: Dataset = serde_json::from_str(include_str!("../assets/japan.json")).unwrap();
        let questions: Vec<String> =
            serde_json::from_str(include_str!("../assets/questions.json")).unwrap();
        let answers = vec!["Ответ".to_string(); questions.len()];
        let goal = "я".repeat(150);
        let theory = "т".repeat(1000);
        let conclusions = "в".repeat(300);
        let mut report = Report {
            student: "Иванов И. И.",
            group: "Группа",
            number: "7",
            title: "Климат",
            stations: vec![0],
            goal: &goal,
            theory: &theory,
            conclusions: &conclusions,
            results: "Рост температуры (см. рис. 1):",
            answers: &answers,
            graphs: vec![Figure {
                title: "Температура",
                png: "preview",
            }],
        };
        let ready = |r: &Report<'_>| r.validate(Some(&dataset), &questions).is_ok();
        assert!(ready(&report));
        assert!(report.validate(None, &questions).is_err());
        assert_eq!(char_count("  Я Ю  "), 3);
        macro_rules! rejects {
            ($field:ident, $value:expr) => {{
                let original = report.$field;
                report.$field = $value;
                assert!(!ready(&report), "{}", stringify!($field));
                report.$field = original;
            }};
        }
        rejects!(goal, &goal[2..]);
        rejects!(theory, &theory[2..]);
        rejects!(conclusions, &conclusions[2..]);
        rejects!(student, " ");
        rejects!(group, "");
        rejects!(number, "");
        rejects!(title, "");
        rejects!(results, " ");
        rejects!(results, "(см. рис. 1):");
        rejects!(results, "Без ссылки");
        rejects!(results, "Текст (см. рис. 2):");
        rejects!(stations, vec![]);
        rejects!(graphs, vec![]);
        report.graphs[0].title = " ";
        assert!(!ready(&report));
        report.graphs[0].title = "График";
        assert!(ready(&report));
        report.answers = &[];
        assert!(!ready(&report));
        let mut incomplete = answers.clone();
        incomplete[7].clear();
        report.answers = &incomplete;
        assert!(!ready(&report));
    }
}

fn paragraph_text(document: &mut genpdf::Document, line: &str) {
    document.push(elements::Paragraph::new(format!(
        "\u{a0}\u{a0}\u{a0}\u{a0}{}",
        line.trim()
    )));
}

fn chapter(document: &mut genpdf::Document, title: &str) {
    document.push(elements::PageBreak::new());
    document.push(elements::Paragraph::new(title).styled(style::Effect::Bold));
    document.push(elements::Break::new(0.65));
}

// genpdf's Image draws even when it would extend beyond the page. Break
// before the image if there isn't room for it, the gap and two caption lines.
struct FigureSpace(genpdf::Mm);

impl Element for FigureSpace {
    fn render(
        &mut self,
        context: &genpdf::Context,
        area: genpdf::render::Area<'_>,
        style: style::Style,
    ) -> Result<genpdf::RenderResult, genpdf::error::Error> {
        let needed = self.0 + style.line_height(&context.font_cache) * 2.4;
        Ok(genpdf::RenderResult {
            has_more: area.size().height < needed,
            ..Default::default()
        })
    }
}

fn insert_figure(
    document: &mut genpdf::Document,
    figure: &Figure<'_>,
    number: usize,
) -> Result<(), String> {
    let bytes = STANDARD
        .decode(
            figure
                .png
                .strip_prefix("data:image/png;base64,")
                .unwrap_or(figure.png),
        )
        .map_err(|_| format!("Не удалось прочитать рисунок {number}."))?;
    let reader = image::io::Reader::with_format(std::io::Cursor::new(&bytes), ImageFormat::Png);
    let (width, height) = reader.into_dimensions().map_err(|e| e.to_string())?;
    if width == 0 || width > 2400 || height == 0 || height > 1200 {
        return Err(format!("Недопустимый размер рисунка {number}."));
    }
    let image =
        image::load_from_memory_with_format(&bytes, ImageFormat::Png).map_err(|e| e.to_string())?;
    let (width, height) = image.dimensions();
    let px_per_mm = (f64::from(width) / 160.0).max(f64::from(height) / 100.0);
    let picture = elements::Image::from_dynamic_image(DynamicImage::ImageRgb8(image.to_rgb8()))
        .map_err(|e| e.to_string())?
        .with_alignment(Alignment::Center)
        .with_dpi(px_per_mm * 25.4);
    document.push(FigureSpace((f64::from(height) / px_per_mm).into()));
    document.push(elements::Break::new(0.4));
    document.push(picture);
    document.push(
        elements::Paragraph::new(format!("Рисунок {number} — {}", figure.title.trim()))
            .aligned(Alignment::Center),
    );
    document.push(elements::Break::new(0.4));
    Ok(())
}
