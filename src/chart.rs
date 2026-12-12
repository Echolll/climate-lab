use crate::climate::{Chart, Interval, MONTHS};
use eframe::egui::{self, Color32, CursorIcon, PointerButton};
use egui_plot::{
    AxisHints, GridMark, HLine, Line, LineStyle, MarkerShape, Plot, PlotBounds, PlotPoint, Points,
    Polygon,
};
use image::{ImageBuffer, ImageOutputFormat, Rgb, RgbImage};
use plotters::prelude::*;
use plotters::style::register_font;
use std::cell::Cell;
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::OnceLock;

const WIDTH: u32 = 1800;
const HEIGHT: u32 = 640;

pub struct ChartImage {
    rgb: RgbImage,
}

impl ChartImage {
    pub fn preview(&self) -> egui::ColorImage {
        egui::ColorImage::from_rgb([WIDTH as usize, HEIGHT as usize], self.rgb.as_raw())
    }

    pub fn png(&self) -> Result<Vec<u8>, String> {
        let mut bytes = Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(self.rgb.clone())
            .write_to(&mut bytes, ImageOutputFormat::Png)
            .map_err(|error| error.to_string())?;
        Ok(bytes.into_inner())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Navigation {
    #[default]
    Pan,
    Zoom,
    Segment,
}

#[derive(Default)]
pub struct View {
    pub mode: Navigation,
    pub bounds: Option<PlotBounds>,
    previous: Vec<PlotBounds>,
    next: Vec<PlotBounds>,
    pending: Option<PlotBounds>,
    last_motion: Option<f64>,
    anchor: Option<i32>,
    pub draft: Option<Interval>,
}

impl View {
    pub fn reset(&mut self, model: &Chart) {
        *self = Self {
            pending: Some(home_bounds(model)),
            ..Self::default()
        };
    }

    pub fn home(&mut self, model: &Chart) {
        let home = home_bounds(model);
        if self.bounds != Some(home) {
            self.previous.extend(self.bounds);
            self.next.clear();
            self.pending = Some(home);
            self.last_motion = None;
        }
    }

    pub fn has_previous(&self) -> bool {
        !self.previous.is_empty()
    }
    pub fn has_next(&self) -> bool {
        !self.next.is_empty()
    }

    pub fn back(&mut self) {
        if let Some(bounds) = self.previous.pop() {
            self.next.extend(self.bounds);
            self.pending = Some(bounds);
            self.last_motion = None;
        }
    }

    pub fn forward(&mut self) {
        if let Some(bounds) = self.next.pop() {
            self.previous.extend(self.bounds);
            self.pending = Some(bounds);
            self.last_motion = None;
        }
    }

    pub fn set_mode(&mut self, mode: Navigation) {
        self.mode = mode;
        self.anchor = None;
        self.draft = None;
    }

    fn remember_motion(&mut self, bounds: PlotBounds, time: f64, requested: bool) {
        if let Some(previous) = self.bounds.replace(bounds) {
            if !requested && previous != bounds {
                if self.last_motion.is_none_or(|last| time - last > 0.3) {
                    if self.previous.len() == 80 {
                        self.previous.remove(0);
                    }
                    self.previous.push(previous);
                }
                self.next.clear();
                self.last_motion = Some(time);
            }
        }
    }
}

#[derive(Default)]
pub struct Interaction {
    pub segment: Option<Interval>,
    pub remove_overlay: Option<usize>,
}

fn home_bounds(chart: &Chart) -> PlotBounds {
    let basic = chart
        .series
        .iter()
        .flat_map(|line| line.points.iter().filter_map(|&(_, y)| y));
    let fitted = chart
        .overlays
        .iter()
        .flat_map(|line| line.points.iter().map(|&(_, y)| y));
    let (low, high) = basic
        .chain(fitted)
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), y| {
            (low.min(y), high.max(y))
        });
    let y_pad = ((high - low) * 0.09).max(0.35);
    let [first, last] = chart.range.map(f64::from);
    let x_pad = ((last - first) * 0.015).max(0.46);
    PlotBounds::from_min_max([first - x_pad, low - y_pad], [last + x_pad, high + y_pad])
}

fn short_month(x: f64) -> String {
    let month = x.round() as i32;
    if (1..=12).contains(&month) && (x - f64::from(month)).abs() < 0.001 {
        return MONTHS[(month - 1) as usize].chars().take(3).collect();
    }
    String::new()
}

pub fn period(chart: &Chart, x: i32) -> String {
    if chart.x_label == "Месяц" && (1..=12).contains(&x) {
        MONTHS[(x - 1) as usize].into()
    } else {
        x.to_string()
    }
}

pub fn swatch(hex: &str) -> Color32 {
    let RGBColor(red, green, blue) = color(hex);
    Color32::from_rgb(red, green, blue)
}

fn ticks(first: f64, last: f64, count: f64, minimum: f64) -> Vec<GridMark> {
    let raw = ((last - first) / count).max(minimum);
    let power = 10.0_f64.powf(raw.log10().floor());
    let step = [1.0, 2.0, 2.5, 5.0, 10.0]
        .into_iter()
        .map(|one| one * power)
        .find(|&one| one >= raw)
        .unwrap_or(raw);
    let start = (first / step).ceil() * step;
    (0..20)
        .map(|i| start + f64::from(i) * step)
        .take_while(|&x| x <= last)
        .map(|value| GridMark {
            value,
            step_size: step,
        })
        .collect()
}

pub fn show(
    ui: &mut egui::Ui,
    chart: &Chart,
    view: &mut View,
    segments: &[Interval],
    selected: Option<Interval>,
) -> Interaction {
    let is_month = chart.x_label == "Месяц";
    let requested = view.pending.take();
    let sizing = requested
        .or(view.bounds)
        .unwrap_or_else(|| home_bounds(chart));
    let chart_mode = view.mode;
    let width = ui.available_width();
    let height = (ui.ctx().screen_rect().height() * 0.34).clamp(230.0, 410.0);
    let year_ticks = f64::from((width / 90.0).clamp(4.0, 12.0));
    let temp_ticks = f64::from((height / 47.0).clamp(4.0, 8.0));
    let hovered = Cell::new(None);
    let mut plot = Plot::new("temperatures-vector")
        .height(height)
        .show_background(false)
        .show_grid(false)
        .grid_spacing(20.0..=24.0)
        .show_x(true)
        .show_y(false)
        .allow_drag(chart_mode == Navigation::Pan)
        .allow_scroll(false)
        .allow_zoom(chart_mode != Navigation::Segment)
        .allow_double_click_reset(false)
        .allow_boxed_zoom(chart_mode == Navigation::Zoom)
        .boxed_zoom_pointer_button(PointerButton::Primary)
        .custom_x_axes(vec![AxisHints::new_x()
            .label(chart.x_label)
            .label_spacing(30.0..=53.0)
            .formatter(move |mark, _| {
                if is_month {
                    short_month(mark.value)
                } else if mark.step_size < 1.0 {
                    String::new()
                } else {
                    format!("{:.0}", mark.value)
                }
            })])
        .custom_y_axes(vec![AxisHints::new_y()
            .label("Температура, °C")
            .min_thickness(38.0)
            .label_spacing(16.0..=26.0)])
        .y_grid_spacer(move |input| ticks(input.bounds.0, input.bounds.1, temp_ticks, 0.00001))
        .label_formatter(|name, point| {
            if !name.is_empty() {
                hovered.set(Some((name.to_owned(), *point)));
            }
            String::new()
        });
    if is_month {
        plot = plot.x_grid_spacer(|_| {
            (1..=12)
                .map(|month| GridMark {
                    value: f64::from(month),
                    step_size: 1.0,
                })
                .collect()
        });
    } else {
        plot =
            plot.x_grid_spacer(move |input| ticks(input.bounds.0, input.bounds.1, year_ticks, 1.0));
    }
    let mut overlay_ids = Vec::new();
    let response = plot.show(ui, |plot_ui| {
        if let Some(bounds) = requested.or_else(|| view.bounds.is_none().then_some(sizing)) {
            plot_ui.set_plot_bounds(bounds);
        }
        let [_, bottom] = sizing.min();
        let [_, top] = sizing.max();
        for mark in ticks(bottom, top, temp_ticks, 0.00001) {
            let ink = if mark.value.abs() < 1e-8 {
                Color32::from_rgb(188, 206, 222)
            } else {
                Color32::from_rgb(224, 233, 241)
            };
            plot_ui.hline(
                HLine::new("", mark.value)
                    .color(ink)
                    .width(1.0_f32)
                    .allow_hover(false),
            );
        }
        let band = |[from, to]: Interval, active| {
            let (left, right) = if from == to {
                (f64::from(from) - 0.15, f64::from(to) + 0.15)
            } else {
                (f64::from(from), f64::from(to))
            };
            Polygon::new(
                "",
                vec![[left, bottom], [right, bottom], [right, top], [left, top]],
            )
            .fill_color(Color32::from_rgba_unmultiplied(
                35,
                101,
                160,
                if active { 35 } else { 15 },
            ))
            .stroke(egui::Stroke::NONE)
            .allow_hover(false)
        };
        for &range in segments {
            plot_ui.polygon(band(range, false));
        }
        if let Some(range) = view.draft.or(selected) {
            plot_ui.polygon(band(range, true));
        }
        for series in &chart.series {
            let ink = swatch(series.color);
            for segment in series
                .points
                .split(|(_, point)| point.is_none())
                .filter(|part| !part.is_empty())
            {
                let points: Vec<_> = segment
                    .iter()
                    .filter_map(|&(x, y)| y.map(|y| [f64::from(x), y]))
                    .collect();
                if points.len() > 1 {
                    plot_ui.line(
                        Line::new(&series.label, points.clone())
                            .color(ink)
                            .width(1.65_f32),
                    );
                }
                plot_ui.points(
                    Points::new(&series.label, points)
                        .color(ink)
                        .radius(2.5_f32),
                );
            }
        }
        for (i, line) in chart.overlays.iter().enumerate() {
            let label = if line.dotted {
                "Средняя"
            } else {
                "Тренд"
            };
            let id = egui::Id::new(("analysis-line", i));
            overlay_ids.push((id, line.overlay));
            let points = line.points.map(|(x, y)| [f64::from(x), y]).to_vec();
            if line.points[0].0 == line.points[1].0 {
                plot_ui.points(
                    Points::new(label, vec![points[0]])
                        .id(id)
                        .color(swatch(line.color))
                        .radius(4.0_f32),
                );
            } else {
                plot_ui.line(
                    Line::new(label, points)
                        .id(id)
                        .color(swatch(line.color))
                        .width(2.0_f32)
                        .style(if line.dotted {
                            LineStyle::dotted_dense()
                        } else {
                            LineStyle::dashed_loose()
                        }),
                );
            }
        }
        for marker in &chart.extrema {
            let name = format!(
                "{} · {}",
                if marker.maximum {
                    "Максимум"
                } else {
                    "Минимум"
                },
                marker.label
            );
            plot_ui.points(
                Points::new(name, vec![[f64::from(marker.point.0), marker.point.1]])
                    .shape(if marker.maximum {
                        MarkerShape::Up
                    } else {
                        MarkerShape::Down
                    })
                    .color(if marker.maximum {
                        Color32::from_rgb(185, 56, 46)
                    } else {
                        Color32::from_rgb(22, 94, 151)
                    })
                    .radius(5.5_f32),
            );
        }
    });
    if let Some((name, point)) = hovered.into_inner() {
        let detail = format!(
            "{} · {:.2} °C",
            period(chart, point.x.round() as i32),
            point.y
        );
        paint_chart_tooltip(
            ui.painter(),
            *response.transform.frame(),
            response.transform.position_from_point(&point),
            name,
            detail,
        );
    }
    let mut interaction = Interaction::default();
    let now = ui.input(|input| input.time);
    view.remember_motion(*response.transform.bounds(), now, requested.is_some());
    if sizing != *response.transform.bounds() {
        ui.ctx().request_repaint();
    }
    if chart_mode == Navigation::Segment {
        response
            .response
            .clone()
            .on_hover_cursor(CursorIcon::Crosshair);
        if let Some(position) = response.response.interact_pointer_pos().or_else(|| {
            response
                .response
                .drag_stopped_by(PointerButton::Primary)
                .then(|| ui.input(|i| i.pointer.latest_pos()))
                .flatten()
        }) {
            let coordinate = |position| {
                response
                    .transform
                    .value_from_position(position)
                    .x
                    .round()
                    .clamp(f64::from(chart.range[0]), f64::from(chart.range[1]))
                    as i32
            };
            let x = coordinate(position);
            if response.response.drag_started_by(PointerButton::Primary) {
                let origin = ui
                    .input(|input| input.pointer.press_origin())
                    .unwrap_or(position);
                view.anchor = Some(coordinate(origin));
            }
            if let Some(start) = view.anchor {
                let range = [start.min(x), start.max(x)];
                if response.response.drag_stopped_by(PointerButton::Primary) {
                    interaction.segment = Some(range);
                    view.set_mode(Navigation::Pan);
                } else {
                    view.draft = Some(range);
                    ui.ctx().request_repaint();
                }
            }
        }
    } else if response.response.double_clicked_by(PointerButton::Primary) {
        interaction.remove_overlay = overlay_ids
            .iter()
            .find_map(|&(id, index)| (Some(id) == response.hovered_plot_item).then_some(index));
        if interaction.remove_overlay.is_none() {
            if let Some(pointer) = response.response.interact_pointer_pos() {
                interaction.remove_overlay = chart.overlays.iter().rev().find_map(|line| {
                    let [a, b] = line.points.map(|(x, y)| {
                        response
                            .transform
                            .position_from_point(&PlotPoint::new(x, y))
                    });
                    let delta = b - a;
                    let t = if delta.length_sq() > 0.0 {
                        ((pointer - a).dot(delta) / delta.length_sq()).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    (pointer.distance(a + t * delta) < 6.0).then_some(line.overlay)
                });
            }
        }
    }
    interaction
}

fn paint_chart_tooltip(
    painter: &egui::Painter,
    plot: egui::Rect,
    point: egui::Pos2,
    name: String,
    detail: String,
) {
    let padding = egui::vec2(11.0, 8.0);
    let spacing = 3.0;
    let gap = 12.0;
    let bounds = plot.shrink(5.0);
    let text_width = (bounds.width() - 2.0 * padding.x).clamp(1.0, 270.0);
    let name = painter.layout(
        name,
        egui::FontId::proportional(16.0),
        Color32::from_rgb(19, 38, 59),
        text_width,
    );
    let detail = painter.layout(
        detail,
        egui::FontId::proportional(15.0),
        Color32::from_rgb(43, 62, 80),
        text_width,
    );
    let size = egui::vec2(
        name.size().x.max(detail.size().x),
        name.size().y + spacing + detail.size().y,
    ) + 2.0 * padding;
    let mut origin = point + egui::vec2(gap, -size.y - gap);
    if origin.x + size.x > bounds.right() {
        origin.x = point.x - size.x - gap;
    }
    if origin.y < bounds.top() {
        origin.y = point.y + gap;
    }
    let farthest = (bounds.max - size).max(bounds.min);
    origin = origin.max(bounds.min).min(farthest);
    let rect = egui::Rect::from_min_size(origin, size);
    painter.rect_filled(rect, 7.0, Color32::WHITE);
    painter.rect_stroke(
        rect,
        7.0,
        egui::Stroke::new(1.0_f32, Color32::from_rgb(130, 156, 182)),
        egui::StrokeKind::Inside,
    );
    let text_origin = origin + padding;
    let detail_origin = text_origin + egui::vec2(0.0, name.size().y + spacing);
    painter.galley(text_origin, name, Color32::BLACK);
    painter.galley(detail_origin, detail, Color32::BLACK);
}

fn font() -> &'static str {
    static FONT: OnceLock<&str> = OnceLock::new();
    FONT.get_or_init(|| {
        let mut paths = Vec::new();
        if let Some(windows) = std::env::var_os("WINDIR") {
            paths.push(PathBuf::from(windows).join("Fonts").join("segoeui.ttf"));
        }
        paths.extend(
            [
                "/System/Library/Fonts/Supplemental/Arial.ttf",
                "/usr/share/fonts/truetype/liberation2/LiberationSans-Regular.ttf",
                "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
                "/usr/share/fonts/TTF/LiberationSans-Regular.ttf",
                "/usr/share/fonts/TTF/DejaVuSans.ttf",
            ]
            .into_iter()
            .map(PathBuf::from),
        );
        for path in paths {
            if let Ok(bytes) = std::fs::read(path) {
                if register_font(
                    "lab-sans",
                    FontStyle::Normal,
                    Box::leak(bytes.into_boxed_slice()),
                )
                .is_ok()
                {
                    return "lab-sans";
                }
            }
        }
        "sans-serif"
    })
}

fn color(hex: &str) -> RGBColor {
    let value = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0x1769a8);
    RGBColor((value >> 16) as u8, (value >> 8) as u8, value as u8)
}

fn inside((x, y): (f64, f64), view: PlotBounds) -> bool {
    let [left, bottom] = view.min();
    let [right, top] = view.max();
    (left..=right).contains(&x) && (bottom..=top).contains(&y)
}

fn clip_line(a: (f64, f64), b: (f64, f64), view: PlotBounds) -> Option<[(f64, f64); 2]> {
    let mut start = 0.0_f64;
    let mut end = 1.0_f64;
    for (axis, from, to) in [(0, a.0, b.0), (1, a.1, b.1)] {
        let lower = view.min()[axis];
        let upper = view.max()[axis];
        let delta = to - from;
        if delta == 0.0 {
            if !(lower..=upper).contains(&from) {
                return None;
            }
        } else {
            let t0 = (lower - from) / delta;
            let t1 = (upper - from) / delta;
            start = start.max(t0.min(t1));
            end = end.min(t0.max(t1));
            if start > end {
                return None;
            }
        }
    }
    let point = |t| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
    Some([point(start), point(end)])
}

pub fn render(
    chart: &Chart,
    bounds: Option<PlotBounds>,
    segments: &[Interval],
) -> Result<ChartImage, String> {
    let mut buffer = vec![255; WIDTH as usize * HEIGHT as usize * 3];
    let result: Result<(), Box<dyn std::error::Error>> = (|| {
        let root = BitMapBackend::with_buffer(&mut buffer, (WIDTH, HEIGHT)).into_drawing_area();
        root.fill(&WHITE)?;
        let bounds = bounds.unwrap_or_else(|| home_bounds(chart));
        let [first, min] = bounds.min();
        let [last, max] = bounds.max();
        let font = font();
        let mut area = ChartBuilder::on(&root)
            .caption(
                &chart.title,
                (font, 27).into_font().color(&RGBColor(23, 42, 61)),
            )
            .margin(20)
            .x_label_area_size(44)
            .y_label_area_size(66)
            .build_cartesian_2d(first..last, min..max)?;
        let is_month = chart.x_label == "Месяц";
        area.configure_mesh()
            .x_labels(if is_month {
                12
            } else {
                12.min((last - first + 1.0).max(2.0) as usize)
            })
            .y_labels(7)
            .disable_x_mesh()
            .max_light_lines(0)
            .x_label_formatter(&|x| {
                if is_month {
                    short_month(*x)
                } else {
                    if (*x - x.round()).abs() < 0.001 {
                        format!("{x:.0}")
                    } else {
                        String::new()
                    }
                }
            })
            .y_label_formatter(&|y| format!("{y:.1}"))
            .axis_desc_style((font, 16))
            .label_style((font, 16))
            .light_line_style(RGBColor(223, 231, 238))
            .bold_line_style(RGBColor(218, 228, 238))
            .x_desc(chart.x_label)
            .y_desc("Температура, °C")
            .draw()?;
        for &[left, right] in segments {
            let left = f64::from(left).max(first);
            let right = f64::from(right).min(last);
            if left <= right {
                area.draw_series(std::iter::once(Rectangle::new(
                    [(left, min), (right, max)],
                    RGBColor(35, 101, 160).mix(0.08).filled(),
                )))?;
            }
        }
        for series in &chart.series {
            let ink = color(series.color);
            let mut first_segment = true;
            for segment in series
                .points
                .split(|point| point.1.is_none())
                .filter(|segment| !segment.is_empty())
            {
                let points: Vec<_> = segment
                    .iter()
                    .filter_map(|&(x, y)| y.map(|y| (f64::from(x), y)))
                    .collect();
                if points.len() > 1 {
                    let line = area.draw_series(points.windows(2).filter_map(|pair| {
                        clip_line(pair[0], pair[1], bounds)
                            .map(|points| PathElement::new(points.to_vec(), ink.stroke_width(2)))
                    }))?;
                    if first_segment && chart.series.len() <= 10 {
                        line.label(&series.label).legend(move |(x, y)| {
                            PathElement::new(vec![(x, y), (x + 24, y)], ink.stroke_width(2))
                        });
                        first_segment = false;
                    }
                }
                area.draw_series(
                    points
                        .into_iter()
                        .filter(|&point| inside(point, bounds))
                        .map(|point| Circle::new(point, 3, ink.filled())),
                )?;
            }
        }
        for line in &chart.overlays {
            let ink = color(line.color);
            let [(from, start), (to, end)] = line.points;
            let period = if line.dotted { 3 } else { 7 };
            if from == to {
                let point = (f64::from(from), start);
                if inside(point, bounds) {
                    area.draw_series(std::iter::once(Circle::new(point, 4, ink.filled())))?;
                }
            } else {
                area.draw_series((from..to).step_by(period).filter_map(|left| {
                    let right = (left + (period as i32 + 1) / 2).min(to);
                    let value =
                        |x| start + (end - start) * f64::from(x - from) / f64::from(to - from);
                    clip_line(
                        (f64::from(left), value(left)),
                        (f64::from(right), value(right)),
                        bounds,
                    )
                    .map(|points| PathElement::new(points.to_vec(), ink.stroke_width(2)))
                }))?;
            }
        }
        for mark in &chart.extrema {
            let edge = if mark.maximum { RED } else { BLUE };
            let point = (f64::from(mark.point.0), mark.point.1);
            if !inside(point, bounds) {
                continue;
            }
            area.draw_series(std::iter::once(Circle::new(point, 6, edge.filled())))?;
            area.draw_series(std::iter::once(Circle::new(
                point,
                4,
                color(mark.color).filled(),
            )))?;
        }
        if chart.series.len() <= 10 {
            area.configure_series_labels()
                .label_font((font, 17))
                .background_style(WHITE.mix(0.90))
                .border_style(RGBColor(208, 221, 233))
                .position(SeriesLabelPosition::UpperLeft)
                .draw()?;
        }
        root.present()?;
        Ok(())
    })();
    result.map_err(|error| format!("Не удалось построить график: {error}"))?;
    let rgb: ImageBuffer<Rgb<u8>, _> =
        ImageBuffer::from_raw(WIDTH, HEIGHT, buffer).expect("fixed RGB dimensions");
    Ok(ChartImage { rgb })
}
