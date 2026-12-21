/// Whether this platform lets a window disappear and be brought back.
///
/// Wayland leaves that to the compositor: winit's backend ignores a request to
/// hide a surface, refuses to unminimize one, and its focus request does
/// nothing, so a close there has to minimize instead and the window comes back
/// from the task bar.
fn window_can_hide() -> bool {
    #[cfg(unix)]
    {
        std::env::var_os("WAYLAND_DISPLAY").is_none()
    }

    #[cfg(not(unix))]
    {
        true
    }
}

/// Whether the session asked for a start without the window: the entry written
/// for starting at login passes `--minimized`.
fn starts_minimized() -> bool {
    std::env::args().any(|argument| argument == "--minimized")
}

/// Starts through XWayland rather than on Wayland itself.
///
/// Closing the window to the tray is the point of this application, and Wayland
/// will not let a window be hidden — a hidden window cannot be brought back
/// either, since it is the compositor that owns both. Under X11 both work, so
/// the session is asked for X11 whenever it offers one: winit picks Wayland the
/// moment a session advertises it, which leaves clearing the variable as the
/// only way to say otherwise.
///
/// A session with no X display at all keeps its native Wayland window, and
/// `DSMON_NATIVE_WAYLAND=1` asks for that on purpose.
#[cfg(target_os = "linux")]
pub(crate) fn prefer_x11() {
    if std::env::var("DSMON_NATIVE_WAYLAND")
        .is_ok_and(|value| value == "1" || value.eq_ignore_ascii_case("true"))
    {
        return;
    }
    if std::env::var_os("DISPLAY").is_none() {
        return;
    }

    std::env::remove_var("WAYLAND_DISPLAY");
    let _ = dsmon_core::storage::log_line(
        "Opening the window through XWayland, which can hide it to the tray.",
    );
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn prefer_x11() {}

/// Hands a URL to the desktop.
fn open_url(url: &str) {
    #[cfg(target_os = "linux")]
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();

    #[cfg(windows)]
    {
        // `cmd /C start` flashes a console window and would happily interpret
        // a URL as a command; the shell API opens the default browser and is
        // restricted here to https links.
        if !url.starts_with("https://") {
            let _ =
                dsmon_core::storage::log_line(&format!("Refusing to open a non-https link: {url}"));
            return;
        }
        use std::os::windows::ffi::OsStrExt;
        let wide = |text: &str| -> Vec<u16> {
            std::ffi::OsStr::new(text)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect()
        };
        let operation = wide("open");
        let file = wide(url);
        unsafe {
            windows_sys::Win32::UI::Shell::ShellExecuteW(
                std::ptr::null_mut(),
                operation.as_ptr(),
                file.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                1,
            );
        }
    }
}
