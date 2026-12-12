use crate::climate::{Dataset, Station};
use encoding_rs::WINDOWS_1251;
use regex::Regex;
use scraper::{ElementRef, Html, Selector};
use serde::Serialize;
use std::collections::{BTreeMap, HashSet};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use url::Url;

const CATALOG: &str = "https://www.pogodaiklimat.ru/history.php";

#[derive(Clone, Serialize)]
pub struct Location {
    pub name: String,
    pub url: String,
}

#[derive(Serialize)]
pub struct Catalog {
    pub items: Vec<Location>,
    pub has_stations: bool,
}

pub enum StationProgress {
    Listed(usize),
    Checking { index: usize, name: String },
    Checked(usize),
}

fn official(url: &Url) -> bool {
    matches!(url.scheme(), "https" | "http")
        && matches!(
            url.host_str(),
            Some("www.pogodaiklimat.ru" | "pogodaiklimat.ru")
        )
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
}

pub(crate) fn list_url(input: &str) -> Result<Url, String> {
    let mut url = Url::parse(input.trim()).map_err(|_| "Укажите ссылку на список станций.")?;
    if !official(&url) || url.path() != "/history.php" {
        return Err("Нужна ссылка на страницу history.php сайта pogodaiklimat.ru.".into());
    }
    let _ = url.set_scheme("https");
    url.set_fragment(None);
    Ok(url)
}

fn fetch(url: &Url) -> Result<Html, String> {
    let mut command = Command::new(if cfg!(windows) { "curl.exe" } else { "curl" });
    command.args([
        "--disable",
        "--fail",
        "--silent",
        "--show-error",
        "--compressed",
        "--proto",
        "=https",
        "--max-time",
        "22",
        "--connect-timeout",
        "6",
        "--user-agent",
        "Mozilla/5.0 (compatible; ClimateLab/0.1; educational use)",
        "--header",
        "Accept-Language: ru,en;q=0.8",
        "--max-filesize",
        "5000000",
        "--",
        url.as_str(),
    ]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // Keep the utility console hidden.
    }
    let output = command
        .output()
        .map_err(|error| format!("Не удалось запустить curl: {error}"))?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "Сайт «Погода и климат» не ответил: {}",
            detail.trim()
        ));
    }
    let text = match std::str::from_utf8(&output.stdout) {
        Ok(text) => std::borrow::Cow::Borrowed(text.trim_start_matches('\u{feff}')),
        Err(_) => WINDOWS_1251.decode(&output.stdout).0,
    };
    Ok(Html::parse_document(&text))
}

fn sel(pattern: &str) -> Selector {
    Selector::parse(pattern).expect("static HTML selector")
}

fn text(element: ElementRef<'_>) -> String {
    element
        .text()
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ")
}

fn links(page: &Html, url: &Url) -> Vec<(String, Url)> {
    page.select(&sel("a[href]"))
        .filter_map(|element| {
            let name = text(element);
            let mut target = url.join(element.value().attr("href")?.trim()).ok()?;
            if name.is_empty() || !official(&target) {
                return None;
            }
            let _ = target.set_scheme("https");
            target.set_fragment(None);
            Some((name, target))
        })
        .collect()
}

fn param(url: &Url, wanted: &str) -> Option<String> {
    url.query_pairs()
        .find(|(key, _)| key == wanted)
        .map(|(_, value)| value.into_owned())
}

fn station_link(url: &Url) -> bool {
    url.path().strip_prefix("/history/").is_some_and(|path| {
        !path.contains('/') && (path.ends_with(".htm") || path.ends_with(".html"))
    })
}

pub fn catalog(input: Option<&str>) -> Result<Catalog, String> {
    let url = list_url(input.unwrap_or(CATALOG))?;
    let page = fetch(&url)?;
    let country = param(&url, "id");
    let links = links(&page, &url);
    let has_stations = country.is_some() && links.iter().any(|(_, target)| station_link(target));
    let mut seen = HashSet::new();
    let mut items = links
        .into_iter()
        .filter_map(|(name, target)| {
            let id = param(&target, "id")?;
            let region = param(&target, "region");
            if target.path() != "/history.php" || id.is_empty() {
                return None;
            }
            match &country {
                None if region.is_some() => return None,
                Some(country) if *country != id || region.is_none() => return None,
                _ => {}
            }
            seen.insert((id, region)).then(|| Location {
                name,
                url: target.to_string(),
            })
        })
        .collect::<Vec<_>>();
    items.sort_by_cached_key(|item| item.name.to_lowercase());
    Ok(Catalog {
        items,
        has_stations,
    })
}

pub fn load(
    input: &str,
    name: &str,
    progress: impl Fn(StationProgress) + Sync,
) -> Result<Dataset, String> {
    let url = list_url(input)?;
    let page = fetch(&url)?;
    let region = if name.trim().is_empty() {
        page.select(&sel("title"))
            .next()
            .map(text)
            .and_then(|title| {
                title
                    .split_once(':')
                    .map(|(_, location)| location.trim().to_owned())
            })
            .filter(|t| !t.is_empty())
            .or_else(|| page.select(&sel("h3")).next().map(text))
            .ok_or("На странице не указано название региона.")?
    } else {
        name.trim().to_owned()
    };
    let mut seen = HashSet::new();
    let candidates: Vec<_> = links(&page, &url)
        .into_iter()
        .filter(|(_, target)| station_link(target) && seen.insert(target.to_string()))
        .collect();
    if candidates.is_empty() {
        return Err("На выбранной странице нет ссылок на станции.".into());
    }
    progress(StationProgress::Listed(candidates.len()));
    let next = AtomicUsize::new(0);
    let mut stations = thread::scope(|scope| {
        let workers = (0..candidates.len().min(6))
            .map(|_| {
                scope.spawn(|| {
                    let mut stations = Vec::new();
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some((name, target)) = candidates.get(index) else {
                            break;
                        };
                        progress(StationProgress::Checking {
                            index,
                            name: name.clone(),
                        });
                        if let Ok(page) = fetch(target) {
                            if let Some(station) = station(&page, name, target) {
                                stations.push(station);
                            }
                        }
                        progress(StationProgress::Checked(index));
                    }
                    stations
                })
            })
            .collect::<Vec<_>>();
        workers
            .into_iter()
            .flat_map(|worker| worker.join().expect("station worker"))
            .collect::<Vec<_>>()
    });
    let usable = stations.len();
    if usable == 0 {
        return Err("Не удалось загрузить таблицу ни одной станции.".into());
    }
    stations.sort_by_cached_key(|station| {
        (
            -(station.last() - station.first()),
            station.missing(),
            station.name.to_lowercase(),
        )
    });
    stations.truncate(5);
    Ok(Dataset {
        region,
        stations,
        checked: candidates.len(),
        usable,
        offline: false,
    })
}

fn year(text: &str) -> Option<i32> {
    if text.trim().len() != 4 {
        return None;
    }
    text.trim()
        .parse::<i32>()
        .ok()
        .filter(|year| (1700..=2099).contains(year))
}

fn normalized(value: &str) -> String {
    value
        .to_lowercase()
        .chars()
        .filter(|character| character.is_alphabetic())
        .collect()
}

fn station(page: &Html, name: &str, url: &Url) -> Option<Station> {
    let mut best = BTreeMap::new();
    let mut best_score = (0, 0);
    let mut preceding_years = Vec::new();
    let tr = sel("tr");
    let cell = sel("td, th");
    let number = Regex::new(r"[-+]?\d+(?:\.\d+)?").unwrap();
    let prefixes = [
        ("янв", "jan"),
        ("фев", "feb"),
        ("мар", "mar"),
        ("апр", "apr"),
        ("май", "may"),
        ("июн", "jun"),
        ("июл", "jul"),
        ("авг", "aug"),
        ("сен", "sep"),
        ("окт", "oct"),
        ("ноя", "nov"),
        ("дек", "dec"),
    ];
    for table in page.select(&sel("table")) {
        let rows = table
            .select(&tr)
            .map(|row| row.select(&cell).map(text).collect::<Vec<_>>())
            .filter(|row| !row.is_empty())
            .collect::<Vec<_>>();
        if rows
            .first()
            .is_some_and(|row| matches!(normalized(&row[0]).as_str(), "год" | "year"))
        {
            let years = rows
                .iter()
                .skip(1)
                .filter_map(|row| year(&row[0]))
                .collect::<Vec<_>>();
            if !years.is_empty() {
                preceding_years = years;
            }
        }
        for (index, headers) in rows.iter().take(5).enumerate() {
            let mut columns = [None; 13];
            let mut year_column = None;
            for (column, header) in headers.iter().enumerate() {
                let header = normalized(header);
                if let Some(slot) = prefixes
                    .iter()
                    .position(|&(ru, en)| header.starts_with(ru) || header.starts_with(en))
                {
                    columns[slot] = Some(column);
                } else if matches!(header.as_str(), "год" | "year") {
                    year_column = Some(column);
                } else if ["загод", "годовая", "annual", "yearmean", "среднегод"]
                    .iter()
                    .any(|label| header.contains(label))
                {
                    columns[12] = Some(column);
                }
            }
            let count = columns[..12].iter().flatten().count();
            if count < 10 {
                continue;
            }
            let records = rows
                .iter()
                .skip(index + 1)
                .enumerate()
                .filter_map(|(row_index, row)| {
                    let year = if let Some(column) = year_column {
                        year(row.get(column)?)?
                    } else {
                        *preceding_years.get(row_index)?
                    };
                    let values = columns.map(|column| {
                        let value = row.get(column?)?.replace('−', "-").replace(',', ".");
                        let value = number.find(&value)?.as_str().parse::<f64>().ok()?;
                        (-100.0..=70.0)
                            .contains(&value)
                            .then_some((value * 100.0).round() / 100.0)
                    });
                    values.iter().any(Option::is_some).then_some((year, values))
                })
                .collect::<BTreeMap<_, _>>();
            let score = (records.len(), count);
            if !records.is_empty() && score > best_score {
                best_score = score;
                best = records;
            }
        }
    }
    if best.is_empty() {
        return None;
    }
    let name = page
        .select(&sel("title"))
        .next()
        .map(text)
        .and_then(|title| {
            let (_, candidate) = title.split_once(':')?;
            let candidate = candidate.trim().split(" (").next()?.trim();
            (!candidate.is_empty()).then(|| candidate.to_owned())
        })
        .unwrap_or_else(|| name.to_owned());
    let body = page
        .select(&sel("body"))
        .next()
        .map(text)
        .unwrap_or_default();
    let coordinate = |labels: &str, negative: &[&str]| {
        let pattern = format!(
            r"(?i)(?:{labels})\s*[:=]?\s*(-?\d{{1,3}}(?:[.,]\d+)?)\s*°?\s*(с\.ш\.|ю\.ш\.|в\.д\.|з\.д\.|N|S|E|W)?"
        );
        let fallback = "не указана".to_owned();
        let regex = Regex::new(&pattern).unwrap();
        let Some(found) = regex.captures(&body) else {
            return fallback;
        };
        let Some(value) = found
            .get(1)
            .and_then(|m| m.as_str().replace(',', ".").parse::<f64>().ok())
        else {
            return fallback;
        };
        if found
            .get(2)
            .is_some_and(|m| negative.contains(&m.as_str().to_lowercase().as_str()))
        {
            (-value.abs()).to_string()
        } else {
            value.to_string()
        }
    };
    Some(Station {
        url: url.to_string(),
        name,
        monthly: best,
        latitude: coordinate("широта|latitude|lat", &["ю.ш.", "s"]),
        longitude: coordinate("долгота|longitude|lon", &["з.д.", "w"]),
    })
}
