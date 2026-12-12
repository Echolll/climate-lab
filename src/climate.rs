use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const MONTHS: [&str; 13] = [
    "Январь",
    "Февраль",
    "Март",
    "Апрель",
    "Май",
    "Июнь",
    "Июль",
    "Август",
    "Сентябрь",
    "Октябрь",
    "Ноябрь",
    "Декабрь",
    "За год",
];
pub const COLORS: [&str; 10] = [
    "#1769a8", "#b74721", "#167551", "#844496", "#936719", "#0d737d", "#8c3d58", "#5247b4",
    "#386329", "#9d3e2d",
];

#[derive(Clone, Serialize, Deserialize)]
pub struct Station {
    pub url: String,
    pub name: String,
    pub latitude: String,
    pub longitude: String,
    pub monthly: BTreeMap<i32, [Option<f64>; 13]>,
}

impl Station {
    pub fn first(&self) -> i32 {
        *self.monthly.keys().next().unwrap_or(&0)
    }

    pub fn last(&self) -> i32 {
        *self.monthly.keys().next_back().unwrap_or(&0)
    }

    pub fn missing(&self) -> usize {
        (self.first()..=self.last())
            .map(|year| {
                self.monthly
                    .get(&year)
                    .map_or(13, |row| row.iter().filter(|value| value.is_none()).count())
            })
            .sum()
    }

    fn value(&self, year: i32, month: usize) -> Option<f64> {
        self.monthly.get(&year)?[month]
    }
}

#[derive(Serialize, Deserialize)]
pub struct Dataset {
    pub region: String,
    pub stations: Vec<Station>,
    pub checked: usize,
    pub usable: usize,
    pub offline: bool,
}

impl Dataset {
    pub fn selected(&self, ids: &[usize]) -> Result<Vec<&Station>, String> {
        if ids.is_empty() || ids.len() > self.stations.len() {
            return Err("Выберите хотя бы одну станцию.".into());
        }
        ids.iter()
            .map(|&id| {
                self.stations
                    .get(id)
                    .ok_or_else(|| "Выбранная станция отсутствует.".into())
            })
            .collect()
    }
}

pub type Point = (i32, Option<f64>);
pub type Interval = [i32; 2];

#[derive(Deserialize)]
pub struct ChartSettings {
    pub stations: Vec<usize>,
    pub from: Option<i32>,
    pub to: Option<i32>,
    pub years: Vec<i32>,
    pub months: Vec<usize>,
    pub mode: Mode,
    pub overlays: Vec<Overlay>,
    pub extrema: Extrema,
    pub extrema_ranges: Vec<Interval>,
    pub extrema_per_series: bool,
}

#[derive(Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Annual,
    Monthly,
    Winter,
    Summer,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Extrema {
    None,
    Both,
    Minima,
    Maxima,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OverlayKind {
    Trend,
    Mean,
}

#[derive(Clone, Deserialize)]
pub struct Overlay {
    pub kind: OverlayKind,
    pub range: Option<Interval>,
    pub segment: Option<usize>,
    pub series: Vec<SeriesKey>,
    pub grouped: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SeriesKey(usize, usize);

#[derive(Serialize)]
pub struct Chart {
    pub title: String,
    pub x_label: &'static str,
    pub range: Interval,
    pub series: Vec<Series>,
    pub overlays: Vec<Line>,
    pub extrema: Vec<Marker>,
}

#[derive(Serialize)]
pub struct Series {
    pub key: SeriesKey,
    pub label: String,
    pub color: &'static str,
    pub points: Vec<Point>,
}

#[derive(Serialize)]
pub struct Line {
    pub overlay: usize,
    pub label: String,
    pub color: &'static str,
    pub points: [(i32, f64); 2],
    pub dotted: bool,
}

#[derive(Serialize)]
pub struct Marker {
    pub label: String,
    pub color: &'static str,
    pub point: (i32, f64),
    pub maximum: bool,
    pub interval: Option<Interval>,
}

pub fn chart(dataset: &Dataset, settings: &ChartSettings) -> Result<Chart, String> {
    let stations = dataset.selected(&settings.stations)?;
    let first = settings
        .from
        .unwrap_or_else(|| stations.iter().map(|s| s.first()).min().unwrap());
    let last = settings
        .to
        .unwrap_or_else(|| stations.iter().map(|s| s.last()).max().unwrap());
    if first > last || first < 1700 || last > 2099 {
        return Err("Укажите годы в порядке от меньшего к большему (1700–2099).".into());
    }
    if settings.months.iter().any(|&month| month > 12) || settings.overlays.len() > 50 {
        return Err("Некорректные параметры графика.".into());
    }
    let years: Vec<_> = (first..=last)
        .filter(|year| settings.years.is_empty() || settings.years.contains(year))
        .collect();
    let Some(&first_year) = years.first() else {
        return Err("В указанном интервале нет выбранных лет.".into());
    };
    let by_month = years.len() == 1 && matches!(settings.mode, Mode::Annual | Mode::Monthly);
    let mut months = settings.months.clone();
    if by_month {
        months.retain(|&month| month < 12);
    }
    if months.is_empty() {
        months = if by_month || settings.mode == Mode::Monthly {
            (0..12).collect()
        } else {
            vec![12]
        };
    }
    months.sort_unstable();
    months.dedup();
    let range = if by_month {
        [months[0] as i32 + 1, *months.last().unwrap() as i32 + 1]
    } else {
        [first_year, *years.last().unwrap()]
    };
    let mut series = Vec::new();
    for (station, &id) in stations.into_iter().zip(&settings.stations) {
        if settings.mode == Mode::Monthly && !by_month {
            for &month in &months {
                let points = years
                    .iter()
                    .map(|&year| (year, station.value(year, month)))
                    .collect();
                add_series(
                    &mut series,
                    SeriesKey(id, month),
                    format!("{} · {}", station.name, MONTHS[month]),
                    points,
                );
            }
        } else {
            let points = if by_month {
                months
                    .iter()
                    .map(|&month| ((month + 1) as i32, station.value(first_year, month)))
                    .collect()
            } else {
                years
                    .iter()
                    .map(|&year| {
                        let value = match settings.mode {
                            Mode::Annual => station.value(year, 12),
                            Mode::Winter => seasonal([
                                station.value(year - 1, 11),
                                station.value(year, 0),
                                station.value(year, 1),
                            ]),
                            Mode::Summer => seasonal([
                                station.value(year, 5),
                                station.value(year, 6),
                                station.value(year, 7),
                            ]),
                            Mode::Monthly => unreachable!(),
                        };
                        (year, value)
                    })
                    .collect()
            };
            let period = if by_month {
                15
            } else {
                match settings.mode {
                    Mode::Annual => 12,
                    Mode::Winter => 13,
                    Mode::Summer => 14,
                    Mode::Monthly => unreachable!(),
                }
            };
            add_series(
                &mut series,
                SeriesKey(id, period),
                station.name.clone(),
                points,
            );
        }
    }
    if series.is_empty() {
        return Err("За выбранный период нет данных.".into());
    }
    let mut overlays = Vec::new();
    for (index, overlay) in settings.overlays.iter().enumerate() {
        let [left, right] = overlay.range.unwrap_or(range);
        if left > right {
            return Err("Начало отрезка должно предшествовать концу.".into());
        }
        let selected: Vec<_> = series
            .iter()
            .filter(|line| overlay.series.is_empty() || overlay.series.contains(&line.key))
            .collect();
        let dotted = overlay.kind == OverlayKind::Mean;
        let name = if dotted {
            "Средняя"
        } else {
            "Тренд"
        };
        if overlay.grouped && selected.len() > 1 {
            let mut averages = BTreeMap::<i32, (f64, usize)>::new();
            for line in &selected {
                for (x, y) in observations(line, [left, right]) {
                    let entry = averages.entry(x).or_default();
                    entry.0 += y;
                    entry.1 += 1;
                }
            }
            let means = averages
                .into_iter()
                .map(|(x, (sum, count))| (x, sum / count as f64))
                .collect::<Vec<_>>();
            if let Some(points) = analysis_line(&means, dotted) {
                overlays.push(Line {
                    overlay: index,
                    label: format!(
                        "{name} · группа ({}) · {left}–{right}",
                        selected
                            .iter()
                            .map(|line| line.label.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                    color: "#18243d",
                    points,
                    dotted,
                });
            }
        } else {
            for line in selected {
                let values: Vec<_> = observations(line, [left, right]).collect();
                if let Some(points) = analysis_line(&values, dotted) {
                    overlays.push(Line {
                        overlay: index,
                        label: format!("{name} · {} · {left}–{right}", line.label),
                        color: line.color,
                        points,
                        dotted,
                    });
                }
            }
        }
    }
    let mut extrema = Vec::new();
    let intervals: Vec<_> = if settings.extrema_ranges.is_empty() {
        vec![None]
    } else {
        settings.extrema_ranges.iter().copied().map(Some).collect()
    };
    let groups: Vec<&[Series]> = if settings.extrema_per_series {
        series.chunks(1).collect()
    } else {
        vec![&series]
    };
    for interval in intervals {
        for group in &groups {
            add_extrema(&mut extrema, group, settings.extrema, interval, range);
        }
    }
    let title = match settings.mode {
        Mode::Annual | Mode::Monthly if by_month => {
            format!("Температура по месяцам · {first_year}")
        }
        Mode::Annual => "Среднегодовая температура".to_owned(),
        Mode::Monthly if months.len() == 1 => {
            format!("Температура · {}", MONTHS[months[0]])
        }
        Mode::Monthly => "Среднемесячная температура".into(),
        Mode::Winter => "Зима · декабрь–февраль".into(),
        Mode::Summer => "Лето · июнь–август".into(),
    };
    Ok(Chart {
        title,
        x_label: if by_month { "Месяц" } else { "Год" },
        range,
        series,
        overlays,
        extrema,
    })
}

fn seasonal(values: [Option<f64>; 3]) -> Option<f64> {
    Some((values[0]? + values[1]? + values[2]?) / 3.0)
}

fn add_series(series: &mut Vec<Series>, key: SeriesKey, label: String, points: Vec<Point>) {
    if points.iter().any(|(_, value)| value.is_some()) {
        let color = COLORS[series.len() % COLORS.len()];
        series.push(Series {
            key,
            label,
            points,
            color,
        });
    }
}

fn observations(series: &Series, [left, right]: Interval) -> impl Iterator<Item = (i32, f64)> + '_ {
    series
        .points
        .iter()
        .filter_map(move |&(x, y)| y.filter(|_| (left..=right).contains(&x)).map(|y| (x, y)))
}

fn add_extrema(
    markers: &mut Vec<Marker>,
    series: &[Series],
    kind: Extrema,
    interval: Option<Interval>,
    range: Interval,
) {
    if matches!(kind, Extrema::None) {
        return;
    }
    let mut values: Vec<_> = series
        .iter()
        .flat_map(|line| {
            observations(line, interval.unwrap_or(range)).map(move |point| (line, point))
        })
        .collect();
    for maximum in [false, true] {
        if !matches!(
            (kind, maximum),
            (Extrema::Both, _) | (Extrema::Minima, false) | (Extrema::Maxima, true)
        ) {
            continue;
        }
        values.sort_by(|a, b| {
            let order = if maximum {
                b.1 .1.total_cmp(&a.1 .1)
            } else {
                a.1 .1.total_cmp(&b.1 .1)
            };
            order.then(a.1 .0.cmp(&b.1 .0))
        });
        markers.extend(values.iter().take(3).map(|(line, point)| Marker {
            label: line.label.clone(),
            color: line.color,
            point: *point,
            maximum,
            interval,
        }));
    }
}

fn analysis_line(values: &[(i32, f64)], is_mean: bool) -> Option<[(i32, f64); 2]> {
    let left = values.first()?.0;
    let right = values.last()?.0;
    let count = values.len() as f64;
    let center_y = values.iter().map(|&(_, y)| y).sum::<f64>() / count;
    if is_mean {
        return Some([(left, center_y), (right, center_y)]);
    }
    let center_x = values.iter().map(|&(x, _)| f64::from(x)).sum::<f64>() / count;
    let power = values
        .iter()
        .map(|&(x, _)| (f64::from(x) - center_x).powi(2))
        .sum::<f64>();
    if power == 0.0 {
        return None;
    }
    let slope = values
        .iter()
        .map(|&(x, y)| (f64::from(x) - center_x) * (y - center_y))
        .sum::<f64>()
        / power;
    let predict = |x| center_y + slope * (f64::from(x) - center_x);
    Some([(left, predict(left)), (right, predict(right))])
}
