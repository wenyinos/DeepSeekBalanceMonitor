/// The wash a hovered title-bar button sits on.
fn wash(palette: &Palette) -> Color32 {
    if palette.dark {
        Color32::from_rgba_unmultiplied(0xff, 0xff, 0xff, 22)
    } else {
        Color32::from_rgba_unmultiplied(0x00, 0x00, 0x00, 14)
    }
}

/// Paints one of the six title-bar glyphs.
///
/// Drawn rather than loaded: the tray icon has always been painted in code, and
/// a handful of circles and lines needs no image files beside the executable.
fn paint_glyph(
    ui: &egui::Ui,
    kind: &str,
    centre: egui::Pos2,
    look: &cards::Look<'_>,
    opacity: f32,
    on: bool,
    enabled: bool,
) {
    // A glyph that stands for a switch (the pin) is drawn in the accent colour
    // while it is on, so its state is readable without a legend. A disabled one
    // is drawn faint, which is what "there is nothing to ask for" looks like.
    let colour = if !enabled {
        look.palette.text_secondary.gamma_multiply(0.45)
    } else if on {
        look.palette.accent
    } else {
        look.palette.text_primary.gamma_multiply(0.78)
    };
    let painter = ui.painter();
    let stroke = Stroke::new(if on { 1.9 } else { 1.5 }, colour);

    match kind {
        "close" => {
            let arm = 5.0;
            painter.line_segment(
                [
                    centre + egui::vec2(-arm, -arm),
                    centre + egui::vec2(arm, arm),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    centre + egui::vec2(-arm, arm),
                    centre + egui::vec2(arm, -arm),
                ],
                stroke,
            );
        }
        "settings" => {
            painter.circle_stroke(centre, 5.2, Stroke::new(1.7, colour));
            painter.circle_stroke(centre, 1.9, Stroke::new(1.4, colour));
            for step in 0..6 {
                let angle = step as f32 * std::f32::consts::TAU / 6.0;
                let (sin, cos) = angle.sin_cos();
                painter.line_segment(
                    [
                        centre + egui::vec2(cos * 5.0, sin * 5.0),
                        centre + egui::vec2(cos * 7.8, sin * 7.8),
                    ],
                    Stroke::new(1.9, colour),
                );
            }
        }
        "pin" => {
            painter.circle_stroke(centre + egui::vec2(0.0, -4.0), 3.8, stroke);
            painter.line_segment(
                [
                    centre + egui::vec2(-5.0, -0.5),
                    centre + egui::vec2(5.0, -0.5),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    centre + egui::vec2(0.0, -0.5),
                    centre + egui::vec2(0.0, 7.0),
                ],
                stroke,
            );
        }
        "refresh" => {
            let points: Vec<egui::Pos2> = (0..24)
                .map(|step| {
                    let angle = 0.5 + step as f32 * (std::f32::consts::TAU * 0.8) / 23.0;
                    let (sin, cos) = angle.sin_cos();
                    centre + egui::vec2(cos * 5.5, sin * 5.5)
                })
                .collect();
            painter.add(egui::epaint::PathShape::line(points, stroke));
            painter.add(egui::Shape::convex_polygon(
                vec![
                    centre + egui::vec2(3.0, -7.6),
                    centre + egui::vec2(7.0, -3.4),
                    centre + egui::vec2(1.0, -2.6),
                ],
                colour,
                Stroke::NONE,
            ));
        }
        "opacity" => {
            // Filled from the left in four steps, so the button says which step
            // it is on without a number beside it.
            let radius = 6.0;
            let step = WIDGET_OPACITY_LEVELS
                .iter()
                .position(|level| *level == opacity)
                .unwrap_or(0) as f32;
            let share = (step + 1.0) / WIDGET_OPACITY_LEVELS.len() as f32;
            let edge = radius * (2.0 * share - 1.0);

            if edge >= radius {
                painter.circle_filled(centre, radius, colour);
            } else {
                // The filled part is the circular segment left of the chord at
                // `edge`: its arc runs from `angle` round to `TAU - angle`.
                let angle = (edge / radius).clamp(-1.0, 1.0).acos();
                let points: Vec<egui::Pos2> = (0..=32)
                    .map(|step| {
                        let turn =
                            angle + (std::f32::consts::TAU - 2.0 * angle) * step as f32 / 32.0;
                        let (sin, cos) = turn.sin_cos();
                        centre + egui::vec2(cos * radius, sin * radius)
                    })
                    .collect();
                painter.add(egui::Shape::convex_polygon(points, colour, Stroke::NONE));
            }
            painter.circle_stroke(centre, radius, Stroke::new(1.5, colour));
        }
        "theme" => {
            if look.palette.dark {
                // A sun, for switching to the light scheme.
                painter.circle_filled(centre, 3.4, colour);
                for step in 0..8 {
                    let angle = step as f32 * std::f32::consts::TAU / 8.0;
                    let (sin, cos) = angle.sin_cos();
                    painter.line_segment(
                        [
                            centre + egui::vec2(cos * 5.4, sin * 5.4),
                            centre + egui::vec2(cos * 8.2, sin * 8.2),
                        ],
                        Stroke::new(1.3, colour),
                    );
                }
            } else {
                // A crescent, for switching to the dark one. The bite is taken
                // out with the panel's own colour, which is what sits behind it.
                painter.circle_filled(centre, 6.0, colour);
                painter.circle_filled(centre + egui::vec2(3.6, -2.6), 5.2, look.palette.bg_panel);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod window_tests {
    use super::platform_groups;
    use dsmon_core::widget_api::Platform;

    fn sample(key: &str, id: &str) -> Platform {
        Platform {
            key: key.to_owned(),
            account_id: id.to_owned(),
            ..Platform::default()
        }
    }

    #[test]
    fn merges_only_adjacent_same_platform_accounts() {
        let platforms = vec![
            sample("codearts", "c1"),
            sample("codearts", "c2"),
            sample("deepseek", "d1"),
            sample("codearts", "c3"),
        ];
        let grouped: Vec<Vec<&str>> = platform_groups(&platforms)
            .into_iter()
            .map(|group| {
                group
                    .into_iter()
                    .map(|platform| platform.account_id.as_str())
                    .collect()
            })
            .collect();
        assert_eq!(grouped, vec![vec!["c1", "c2"], vec!["d1"], vec!["c3"]]);
    }
}
