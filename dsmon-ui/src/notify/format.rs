//! Small formatting helpers shared by notification messages and the tray.

/// Renders a budget's remaining busy hours as `12d 3h` / `3h`.
pub(crate) fn format_busy_hours(hours: f64) -> String {
    if !hours.is_finite() || hours <= 0.0 {
        return "--".to_owned();
    }
    let days = (hours / 24.0).floor();
    let remainder = (hours % 24.0).floor();
    if days > 0.0 {
        format!("{days:.0}d {remainder:.0}h")
    } else {
        format!("{remainder:.0}h")
    }
}
