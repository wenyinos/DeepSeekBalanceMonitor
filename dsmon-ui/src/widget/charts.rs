//! The two drawings the widget owns: the balance curve and the activity grid.
//!
//! Neither carries an axis or a legend: the figures above them already say what
//! the numbers are, and a panel this size has no room for anything else.

use chrono::{Datelike, Duration as ChronoDuration, Local, NaiveDate};
use dsmon_core::widget_api::{Day, Point};
use egui::{CornerRadius, Rect, Sense};

use crate::theme::Palette;

/// Height of the balance curve.
pub const CURVE_HEIGHT: f32 = 24.0;

/// The activity grid is seven columns (Monday..Sunday) by five rows, the
/// bottom row being the current week.
const COLUMNS: i64 = 7;
const ROWS: i64 = 5;
const CELL: f32 = 10.0;
const GAP: f32 = 3.0;
const COMPACT_CELL: f32 = 9.0;
const COMPACT_GAP: f32 = 2.5;

/// The balance curve, from the points the application sent.
pub fn balance_curve(ui: &mut egui::Ui, palette: &Palette, points: &[Point]) {
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), CURVE_HEIGHT),
        Sense::hover(),
    );

    if points.len() < 2 {
        // One reading is not a curve. Saying nothing is better than drawing a
        // flat line that looks like a measurement.
        return;
    }

    let (min, max) = points
        .iter()
        .fold((f64::MAX, f64::MIN), |(min, max), point| {
            (min.min(point.v), max.max(point.v))
        });
    // A flat series has no range to scale against; give it one so the line
    // lands in the middle instead of on an edge.
    let span = (max - min).max(f64::EPSILON);
    let (first, last) = (points[0].t, points[points.len() - 1].t);
    let span_t = (last - first).max(1) as f64;

    let at = |point: &Point| {
        let x = rect.left() + rect.width() * ((point.t - first) as f64 / span_t) as f32;
        let y = rect.bottom() - rect.height() * ((point.v - min) / span) as f32;
        egui::pos2(
            x.clamp(rect.left(), rect.right()),
            y.clamp(rect.top(), rect.bottom()),
        )
    };

    let stroke = egui::Stroke::new(1.6, palette.accent);
    let shape = egui::epaint::PathShape::line(points.iter().map(at).collect(), stroke);
    ui.painter().add(shape);

    for end in [points.first(), points.last()].into_iter().flatten() {
        ui.painter().circle_filled(at(end), 2.0, palette.accent);
    }
}

/// The activity grid: a column per weekday and a row per week.
///
/// The payload comes with each day's date already formatted; each date is
/// parsed once into a fixed 35-slot array and every cell reads its slot, so a
/// frame no longer parses a date per cell (previously up to 2,520 parses).
/// The bottom row is the current week, so "today" is always the last visible
/// slot; future days in that row are left blank.
pub fn activity_grid(ui: &mut egui::Ui, palette: &Palette, days: &[Day], compact: bool) {
    let (cell, gap) = if compact {
        (COMPACT_CELL, COMPACT_GAP)
    } else {
        (CELL, GAP)
    };
    let width = COLUMNS as f32 * (cell + gap) - gap;
    let height = ROWS as f32 * (cell + gap) - gap;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), Sense::hover());

    let today = Local::now().date_naive();
    let monday = today - ChronoDuration::days(i64::from(today.weekday().num_days_from_monday()));
    let first = monday - ChronoDuration::days((ROWS - 1) * 7);

    // Index 0 is the oldest visible Monday; the current Monday starts row 4.
    let mut slots: [Option<(NaiveDate, f64)>; 35] = [None; 35];
    for day in days {
        let Ok(date) = NaiveDate::parse_from_str(&day.date, "%Y-%m-%d") else {
            continue;
        };
        let offset = (date - first).num_days();
        if (0..35).contains(&offset) {
            slots[offset as usize] = Some((date, day.used));
        }
    }

    let most = slots
        .iter()
        .filter_map(|slot| slot.map(|(_, used)| used))
        .fold(0.0_f64, f64::max);

    for row in 0..ROWS {
        for column in 0..COLUMNS {
            let index = (row * COLUMNS + column) as usize;
            let date = first + ChronoDuration::days(row * 7 + column);
            if date > today {
                continue;
            }
            let cell_rect = Rect::from_min_size(
                rect.min + egui::vec2(column as f32 * (cell + gap), row as f32 * (cell + gap)),
                egui::vec2(cell, cell),
            );
            let (used, colour) = match slots[index] {
                Some((_, used)) if most > 0.0 => {
                    (used, palette.accent.gamma_multiply(level(used / most)))
                }
                Some((_, used)) => (used, palette.bg_input),
                None => (0.0, palette.bg_input),
            };
            ui.painter()
                .rect_filled(cell_rect, CornerRadius::same(2), colour);

            let response = ui.interact(
                cell_rect,
                ui.id().with(("activity-cell", row, column)),
                Sense::hover(),
            );
            if response.hovered() {
                response.on_hover_text(format!("{} · {:.1}", date.format("%Y-%m-%d"), used));
            }
        }
    }
}

/// Maps a share of the busiest day onto one of four steps.
fn level(share: f64) -> f32 {
    if share >= 0.75 {
        1.0
    } else if share >= 0.5 {
        0.68
    } else if share >= 0.25 {
        0.42
    } else {
        0.22
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grid_has_five_weeks_of_seven_days() {
        assert_eq!(COLUMNS * ROWS, 35);
        let width = COLUMNS as f32 * (CELL + GAP) - GAP;
        let height = ROWS as f32 * (CELL + GAP) - GAP;
        assert_eq!(width, 88.0);
        assert_eq!(height, 62.0);
        let compact_width = COLUMNS as f32 * (COMPACT_CELL + COMPACT_GAP) - COMPACT_GAP;
        let compact_height = ROWS as f32 * (COMPACT_CELL + COMPACT_GAP) - COMPACT_GAP;
        assert_eq!(compact_width, 78.0);
        assert_eq!(compact_height, 55.0);
    }

    #[test]
    fn levels_are_monotonic() {
        assert!(level(0.8) > level(0.6));
        assert!(level(0.6) > level(0.3));
        assert!(level(0.3) > level(0.1));
    }
}
