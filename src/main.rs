#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod chart;
mod climate;
mod export;
mod source;
mod ui;

fn main() -> eframe::Result<()> {
    let title = "Лабораторная по климату";
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/climate-lab.png"))
        .expect("bundled application icon");
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_icon(icon)
            .with_app_id("climate-lab")
            .with_inner_size([1250.0, 850.0])
            .with_min_inner_size([775.0, 580.0]),
        ..Default::default()
    };
    eframe::run_native(
        title,
        options,
        Box::new(|cc| Ok(Box::new(ui::Lab::new(cc)))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{engine::general_purpose::STANDARD, Engine};
    use climate::{ChartSettings, Dataset, Extrema, Mode, Overlay, OverlayKind};

    #[test]
    fn discrete_years_grouped_analysis_and_segment_extrema() {
        let dataset: Dataset = serde_json::from_str(include_str!("../assets/japan.json")).unwrap();
        let mut settings = ChartSettings {
            stations: vec![0, 1],
            from: None,
            to: None,
            years: vec![1990, 2000, 2020],
            months: vec![0, 12],
            mode: Mode::Monthly,
            overlays: vec![],
            extrema: Extrema::Both,
            extrema_ranges: vec![[1995, 2005]],
            extrema_per_series: false,
        };
        let chart = climate::chart(&dataset, &settings).unwrap();
        assert_eq!(chart.series.len(), 4);
        assert_eq!(
            chart.series[0]
                .points
                .iter()
                .map(|point| point.0)
                .collect::<Vec<_>>(),
            settings.years
        );
        assert_eq!(chart.extrema.len(), 6);
        assert!(chart
            .extrema
            .iter()
            .all(|mark| mark.point.0 == 2000 && mark.interval == Some([1995, 2005])));
        settings.overlays = vec![Overlay {
            kind: OverlayKind::Mean,
            range: Some([1990, 2000]),
            segment: Some(0),
            series: vec![chart.series[0].key, chart.series[2].key],
            grouped: true,
        }];
        let chart = climate::chart(&dataset, &settings).unwrap();
        let values = [0, 2]
            .into_iter()
            .flat_map(|i| {
                chart.series[i].points[..2]
                    .iter()
                    .filter_map(|point| point.1)
            })
            .collect::<Vec<_>>();
        let mean = values.iter().sum::<f64>() / values.len() as f64;
        assert_eq!(chart.overlays.len(), 1);
        assert!((chart.overlays[0].points[0].1 - mean).abs() < 1e-10);
        settings.years = vec![2000];
        settings.months = vec![0, 6];
        settings.overlays.clear();
        let chart = climate::chart(&dataset, &settings).unwrap();
        assert_eq!(chart.x_label, "Месяц");
        assert_eq!(
            chart.series[0]
                .points
                .iter()
                .map(|point| point.0)
                .collect::<Vec<_>>(),
            vec![1, 7]
        );
    }

    #[test]
    fn saved_data_builds_a_chart_and_both_exports() {
        let dataset: Dataset = serde_json::from_str(include_str!("../assets/japan.json")).unwrap();
        let settings = ChartSettings {
            stations: vec![0, 1, 2, 3, 4],
            from: Some(1900),
            to: Some(2025),
            years: vec![],
            months: vec![],
            mode: Mode::Annual,
            overlays: vec![Overlay {
                kind: OverlayKind::Trend,
                range: None,
                segment: None,
                series: vec![],
                grouped: false,
            }],
            extrema: Extrema::Both,
            extrema_ranges: vec![],
            extrema_per_series: true,
        };
        let model = climate::chart(&dataset, &settings).unwrap();
        assert_eq!(model.series.len(), 5);
        assert_eq!(model.overlays.len(), 5);
        assert_eq!(model.extrema.len(), 30);
        let image = chart::render(&model, None, &[]).unwrap().png().unwrap();
        let xlsx = export::excel(
            &dataset.selected(&settings.stations).unwrap(),
            "Учебный пример",
            "Демонстрационная",
            &dataset.region,
        )
        .unwrap();
        assert!(xlsx.starts_with(b"PK\x03\x04"));
        let questions: Vec<String> =
            serde_json::from_str(include_str!("../assets/questions.json")).unwrap();
        let answers = vec![
            "Ответ для проверки экспорта.".to_owned();
            questions.len()
        ];
        let goal = "Сравнить долгосрочные изменения среднегодовой температуры воздуха на пяти станциях Японии. ".repeat(4);
        let theory = "Линейный тренд оценивает скорость изменения температуры. Средние значения по станциям рассчитываются по имеющимся измерениям за одинаковый период. ".repeat(12);
        let conclusions = "Для сравнения станций выбран единый период. Положительные наклоны показывают повышение температуры на рассмотренном интервале. ".repeat(6);
        let png = STANDARD.encode(image);
        let results = (1..=11)
            .map(|n| {
                format!(
                    "Годовые температуры пяти станций с трендами и экстремумами (см. рис. {n}):"
                )
            })
            .collect::<Vec<_>>()
            .join("\n\n");
        let mut report = export::Report {
            stations: settings.stations,
            student: "Учебный пример",
            group: "Демонстрационная",
            number: "1",
            title: "Многолетние изменения температуры воздуха",
            goal: &goal,
            theory: &theory,
            results: &results,
            conclusions: &conclusions,
            answers: &[],
            graphs: (1..=11)
                .map(|_| export::Figure {
                    title: "Годовые ряды",
                    png: &png,
                })
                .collect(),
        };
        let err = report.validate(Some(&dataset), &questions).unwrap_err();
        assert!(err.contains("ответы № 1"));
        report.answers = &answers;
        let pdf = export::pdf(report, &dataset, &questions).unwrap();
        assert!(pdf.starts_with(b"%PDF-"));
        let doc = lopdf::Document::load_mem(&pdf).unwrap();
        let images = doc
            .objects
            .values()
            .filter_map(|obj| obj.as_stream().ok())
            .filter(|s| s.dict.get(b"Subtype").and_then(|v| v.as_name_str()).ok() == Some("Image"))
            .collect::<Vec<_>>();
        assert_eq!(images.len(), 11);
        assert!(images.iter().all(|image| {
            image.dict.get(b"Filter").and_then(|v| v.as_name_str()).ok() == Some("FlateDecode")
        }));
        if let Some(directory) = std::env::var_os("CLIMATE_TEST_OUTPUT") {
            let path = std::path::PathBuf::from(directory);
            std::fs::create_dir_all(&path).unwrap();
            std::fs::write(path.join("smoke.pdf"), pdf).unwrap();
            std::fs::write(path.join("smoke.xlsx"), xlsx).unwrap();
        }
    }
}
