impl Widget {
    fn new(
        ctx: &egui::Context,
        config: AppConfig,
        requests: std::sync::Arc<std::sync::Mutex<Vec<crate::instance::Request>>>,
        instance: crate::instance::Guard,
    ) -> Self {
        let stored = Stored {
            position: config.widget_pos,
            size: config.widget_window_size,
        };
        let collapsed = config.widget_collapsed_platforms.iter().cloned().collect();
        let config_mtime = std::fs::metadata(dsmon_core::paths::config_file())
            .and_then(|metadata| metadata.modified())
            .ok();
        let tray_commands: tray::Queue = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let tray = tray::Tray::spawn(
            &config.ui_language,
            std::sync::Arc::clone(&tray_commands),
            ctx,
        );

        Self {
            link: client::Link::start(DAYS[1], ctx.clone()),
            config,
            stored,
            settling: None,
            activity: None,
            visible: true,
            tray,
            tray_commands,
            requests,
            taskbar_tries: 0,
            collapsed,
            config_checked: Instant::now(),
            config_mtime,
            _instance: instance,
        }
    }

    /// Keeps the panel out of the task bar and the window list.
    ///
    /// `_NET_WM_WINDOW_TYPE_UTILITY` says what the window is, not that it
    /// belongs only in the tray: KWin reports `skipTaskbar=false` for such a
    /// window and lists it. The two EWMH states are the explicit answer.
    ///
    /// Nothing here applies under native Wayland, where the window is an
    /// ordinary toplevel and the compositor owns this choice. `prefer_x11`
    /// keeps that path for sessions with no X display at all.
    fn keep_out_of_taskbar(&mut self, frame: &eframe::Frame) {
        // A window can be created before the window manager has taken it over,
        // and a state message about an unmanaged window is dropped. The read
        // back says whether the message landed; the next frame tries again.
        const TRIES: u8 = 10;
        if self.taskbar_tries >= TRIES {
            return;
        }
        self.taskbar_tries += 1;
        match ewmh::skip_taskbar_and_pager(frame) {
            Ok(true) => self.taskbar_tries = TRIES,
            Ok(false) => {}
            Err(error) => {
                self.taskbar_tries = TRIES;
                let _ = dsmon_core::storage::log_line(&format!(
                    "The widget could not be kept out of the task bar: {error}"
                ));
            }
        }
    }

    /// The panel's opacity, in the four steps the button walks through.
    fn opacity(&self) -> f32 {
        widget_opacity_level(self.config.widget_opacity)
    }

    fn look<'a>(&self, palette: &'a Palette, lang: &'a str) -> cards::Look<'a> {
        cards::Look {
            palette,
            lang,
            opacity: self.opacity(),
            show_trend: self.config.widget_show_trend,
        }
    }

    /// The panel's surface, letting the desktop show through by the chosen
    /// step. Only the panel fades: the cards and the text keep their contrast,
    /// or 25% would leave nothing readable.
    fn panel_colour(&self, palette: &Palette) -> Color32 {
        let base = palette.bg_panel;
        let alpha = (self.opacity() * 255.0).round() as u8;
        Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), alpha)
    }

    /// Applies whatever changed in the configuration.
    fn follow_config(&mut self, ctx: &egui::Context) {
        // Reading and parsing the whole configuration every frame is wasted
        // work: check at most every two seconds, and only reload when the file
        // actually changed.
        if self.config_checked.elapsed() < Duration::from_secs(2) {
            return;
        }
        self.config_checked = Instant::now();
        let mtime = std::fs::metadata(dsmon_core::paths::config_file())
            .and_then(|metadata| metadata.modified())
            .ok();
        if mtime.is_some() && mtime == self.config_mtime {
            return;
        }
        self.config_mtime = mtime;
        let fresh = AppConfig::load();

        // The tray entry is the other end of this setting, and unticking it
        // there means the window goes away — which for a window with no close
        // button of its own means this process ends. Only a change counts: a
        // widget started by hand was already running with the setting off.
        if self.config.widget_enabled && !fresh.widget_enabled {
            // Kept in step with the file as well: a position written on this
            // last frame would otherwise carry the old setting back into it.
            self.config = fresh;
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }

        let theme_changed = fresh.ui_theme != self.config.ui_theme
            || fresh.theme != self.config.theme
            || fresh.icon_colors != self.config.icon_colors;
        if theme_changed {
            apply_theme(ctx, &fresh);
        }
        if fresh.ui_language != self.config.ui_language {
            self.tray.set_language(&fresh.ui_language);
        }
        if fresh.widget_always_on_top != self.config.widget_always_on_top {
            let level = if fresh.widget_always_on_top {
                egui::WindowLevel::AlwaysOnTop
            } else {
                egui::WindowLevel::Normal
            };
            ctx.send_viewport_cmd(ViewportCommand::WindowLevel(level));
        }
        self.config = fresh;
    }

    /// Stores where the window ended up, once it has stopped moving.
    fn remember_window(&mut self, ctx: &egui::Context) {
        // The rects in `ViewportInfo` are already in points, which is what the
        // configuration stores: dividing by the scale again here is what once
        // shrank the window a little on every start.
        let observed = ctx.input(|input| {
            let viewport = input.viewport();
            let position = viewport
                .outer_rect
                .or(viewport.inner_rect)
                .map(|rect| [rect.min.x, rect.min.y]);
            let size = viewport
                .inner_rect
                .map(|rect| [rect.width().round(), rect.height().round()]);
            (position, size)
        });

        let (Some(position), Some(size)) = observed else {
            return;
        };
        if self.stored.position == Some(position) && self.stored.size == Some(size) {
            self.settling = None;
            return;
        }

        match self.settling {
            Some((since, last_position, last_size))
                if last_position == position && last_size == size =>
            {
                if since.elapsed() < SETTLE {
                    // Writing on every frame of a drag would put the file to
                    // work for nothing.
                    ctx.request_repaint_after(SETTLE);
                    return;
                }
                self.settling = None;
                self.stored = Stored {
                    position: Some(position),
                    size: Some(size),
                };
                // The file, not this process's copy: the application may have
                // added an account or changed a setting since it was last read,
                // and writing the old copy would take that change back out.
                let mut config = AppConfig::load();
                config.widget_pos = Some(position);
                config.widget_window_size = Some(size);
                let _ = config.save();
                self.config = config;
            }
            _ => self.settling = Some((Instant::now(), position, size)),
        }
    }

    /// Does whatever was picked in the tray menu.
    ///
    /// This runs in `logic` rather than in `ui`, which is what lets the menu
    /// bring the panel back: a window that is not on screen is not drawn, and
    /// anything handled while drawing would never run for it.
    fn drain_tray(&mut self, ctx: &egui::Context) {
        let picked = match self.tray_commands.lock() {
            Ok(mut queue) => std::mem::take(&mut *queue),
            Err(_) => Vec::new(),
        };

        for command in picked {
            match command {
                tray::Command::ToggleWindow => {
                    self.visible = !self.visible;
                    ctx.send_viewport_cmd(ViewportCommand::Visible(self.visible));
                    self.tray.set_visible(self.visible);
                }
                tray::Command::OpenApplication => self.open_application(),
                tray::Command::Quit => self.close(ctx),
            }
        }
    }

    /// Answers a second launch, which cannot do anything but ask.
    ///
    /// The window is already open — that is what being the running copy means
    /// — so the request is only to bring it forward, which is what a user who
    /// started the widget twice was after.
    fn drain_requests(&mut self, ctx: &egui::Context) {
        let asked = match self.requests.lock() {
            Ok(mut queue) => std::mem::take(&mut *queue),
            Err(_) => Vec::new(),
        };
        if asked.contains(&crate::instance::Request::Show) {
            // A second launch wants the panel in front of it, which includes
            // bringing it back if the tray put it away.
            self.visible = true;
            self.tray.set_visible(true);
            ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
    }

    /// Keeps the width where the preset put it.
    ///
    /// Only the height is the user's to change: the panel is one column of
    /// cards, so a wider window would only stretch them, while a taller one
    /// saves scrolling when several subscriptions are configured. A drag of the
    /// right edge is answered by putting the width back and leaving the height
    /// alone.
    fn lock_width(&self, ctx: &egui::Context) {
        let Some(inner) = ctx.input(|input| input.viewport().inner_rect) else {
            return;
        };
        let width = preset(&self.config.widget_size)[0];
        if (inner.width() - width).abs() > 0.5 {
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(egui::vec2(
                width,
                inner.height(),
            )));
        }
    }

    /// Folds or unfolds one platform's account cards.
    fn toggle_collapsed(&mut self, platform: &str) {
        if !self.collapsed.remove(platform) {
            self.collapsed.insert(platform.to_owned());
        }
        // The file, not the stale copy: another process may have changed the
        // account list since this widget last read it.
        let mut config = AppConfig::load();
        config.widget_collapsed_platforms = self.collapsed.iter().cloned().collect();
        let _ = config.save();
        self.config = config;
    }

    /// Turns the next range in the cycle.
    fn next_range(&self) {
        let current = self.link.range();
        let index = DAYS.iter().position(|days| *days == current).unwrap_or(1);
        self.link.set_range(DAYS[(index + 1) % DAYS.len()]);
    }

    /// Closes the widget for good: the application is told not to start it
    /// again, and this process ends.
    fn close(&mut self, ctx: &egui::Context) {
        let mut config = AppConfig::load();
        config.widget_enabled = false;
        let _ = config.save();

        // And the session is told not to start it either: closing this is
        // "not wanted", and an entry left behind would bring it back at the
        // next login.
        if let Err(error) =
            dsmon_core::autostart::set_enabled(dsmon_core::autostart::Program::Widget, false)
        {
            let _ = dsmon_core::storage::log_line(&format!(
                "The widget's start-up entry could not be removed: {error}"
            ));
        }
        // Kept in step with the file: a position written before the window
        // really goes would otherwise carry the old setting back into it.
        self.config = config;
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    /// Raises the application, starting it when it is not running. One call
    /// covers both: it is single-instance, so a second copy hands the request
    /// over and leaves.
    fn open_application(&self) {
        let _ = client::start_application();
    }

    /// One press, one effect.
    fn pressed(&mut self, kind: &str, ctx: &egui::Context) {
        match kind {
            "close" => self.close(ctx),
            "settings" => self.open_application(),
            "refresh" => self.link.check_now(),
            "pin" => {
                let mut config = AppConfig::load();
                config.widget_always_on_top = !config.widget_always_on_top;
                let _ = config.save();
                let level = if config.widget_always_on_top {
                    egui::WindowLevel::AlwaysOnTop
                } else {
                    egui::WindowLevel::Normal
                };
                ctx.send_viewport_cmd(ViewportCommand::WindowLevel(level));
            }
            "opacity" => {
                let step = WIDGET_OPACITY_LEVELS
                    .iter()
                    .position(|level| *level == self.opacity())
                    .unwrap_or(0);
                let mut config = AppConfig::load();
                config.widget_opacity =
                    WIDGET_OPACITY_LEVELS[(step + 1) % WIDGET_OPACITY_LEVELS.len()];
                let _ = config.save();
            }
            "theme" => {
                let mode = theme::toggled(ctx.theme());
                theme::set_mode(ctx, mode);
                let mut config = AppConfig::load();
                config.ui_theme = theme::mode_to_config(mode).to_owned();
                let _ = config.save();
            }
            _ => {}
        }
    }
}

/// Consecutive accounts of one platform, in payload order.
/// Only adjacent entries merge so custom widget ordering is preserved.
fn platform_groups(platforms: &[Platform]) -> Vec<Vec<&Platform>> {
    let mut groups: Vec<Vec<&Platform>> = Vec::new();
    for platform in platforms {
        if let Some(group) = groups
            .last_mut()
            .filter(|group| group[0].key == platform.key)
        {
            group.push(platform);
        } else {
            groups.push(vec![platform]);
        }
    }
    groups
}

/// What an X11 window manager reads to decide where a window belongs.
#[cfg(target_os = "linux")]
mod ewmh {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{AtomEnum, ClientMessageEvent, ConnectionExt as _, EventMask};
    use x11rb::rust_connection::RustConnection;

    /// Asks the window manager to leave the window out of the task bar and the
    /// window list, and says whether both states are now on the window.
    ///
    /// Wayland has no such request, and a window there is a toplevel the
    /// compositor owns; the handle is not X11 and there is nothing to send.
    pub fn skip_taskbar_and_pager(frame: &eframe::Frame) -> Result<bool, String> {
        let handle = frame
            .window_handle()
            .map_err(|error| error.to_string())?
            .as_raw();
        let window = match handle {
            RawWindowHandle::Xlib(handle) => {
                u32::try_from(handle.window).map_err(|_| "window id does not fit in 32 bits")?
            }
            RawWindowHandle::Xcb(handle) => handle.window.get(),
            _ => return Ok(true),
        };

        let (connection, screen) = x11rb::connect(None).map_err(|error| error.to_string())?;
        let root = connection.setup().roots[screen].root;
        let state = atom(&connection, b"_NET_WM_STATE")?;
        let wanted = [
            atom(&connection, b"_NET_WM_STATE_SKIP_TASKBAR")?,
            atom(&connection, b"_NET_WM_STATE_SKIP_PAGER")?,
        ];

        if holds(&connection, window, state, &wanted)? {
            return Ok(true);
        }

        for property in wanted {
            // EWMH: action 1 is "add", the source indication says an ordinary
            // application asked, and either mask reaches the window manager.
            let event = ClientMessageEvent::new(32, window, state, [1, property, 0, 1, 0]);
            connection
                .send_event(
                    false,
                    root,
                    EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                    event,
                )
                .map_err(|error| error.to_string())?
                .check()
                .map_err(|error| error.to_string())?;
        }
        connection.flush().map_err(|error| error.to_string())?;

        holds(&connection, window, state, &wanted)
    }

    /// Whether the window's `_NET_WM_STATE` already carries every atom.
    fn holds(
        connection: &RustConnection,
        window: u32,
        state: u32,
        wanted: &[u32],
    ) -> Result<bool, String> {
        let reply = connection
            .get_property(false, window, state, AtomEnum::ATOM, 0, 32)
            .map_err(|error| error.to_string())?
            .reply()
            .map_err(|error| error.to_string())?;
        let present: Vec<u32> = reply
            .value32()
            .map(|atoms| atoms.collect())
            .unwrap_or_default();
        Ok(wanted.iter().all(|atom| present.contains(atom)))
    }

    fn atom(connection: &RustConnection, name: &[u8]) -> Result<u32, String> {
        connection
            .intern_atom(false, name)
            .map_err(|error| error.to_string())?
            .reply()
            .map(|reply| reply.atom)
            .map_err(|error| error.to_string())
    }
}

/// The platform has no such states; Windows removes the window from its task
/// bar through the window attributes instead.
#[cfg(not(target_os = "linux"))]
mod ewmh {
    pub fn skip_taskbar_and_pager(_frame: &eframe::Frame) -> Result<bool, String> {
        Ok(true)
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
