//! Windows tray: the Win32 notification area via `tray-icon`.
//!
//! The menu belongs to muda, and both menu picks and clicks arrive through its
//! global channels. Handlers are installed here rather than polled, so a click
//! reaches the interface even while it is idle.

use std::sync::{Arc, Mutex};

use dsmon_core::icon::{self, IconSpec, IconTheme};
use tray_icon::{
    menu::{Menu, MenuEvent, MenuItem},
    MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
};

use super::{Command, Status};

/// Menu ids, as they come back through `MenuEvent`.
const ID_BALANCE: &str = "view-balance";
const ID_OPEN: &str = "open-window";
const ID_REFRESH: &str = "refresh";
const ID_WIDGET: &str = "toggle-widget";
const ID_SETTINGS: &str = "settings";
const ID_QUIT: &str = "quit";

/// Keeps the tray icon registered for as long as it is held.
pub struct TrayHandle {
    icon: TrayIcon,
    /// Entries whose text follows the interface language, so they have to be
    /// reachable after the menu is built.
    items: Items,
    /// Whether the widget is meant to be up. Its entry says what picking it
    /// would do, which changes with the setting.
    widget: std::sync::atomic::AtomicBool,
    /// The language in force, kept so the widget's entry can be reworded
    /// without waiting for a language change.
    lang: Mutex<String>,
}

struct Items {
    balance: MenuItem,
    open: MenuItem,
    refresh: MenuItem,
    widget: MenuItem,
    settings: MenuItem,
    quit: MenuItem,
}

impl Drop for TrayHandle {
    fn drop(&mut self) {
        crate::notify::windows::forget_icon();
    }
}

impl Items {
    /// The entries whose wording never changes with the state. The widget's is
    /// relabelled from [`TrayHandle::set_widget`] instead.
    fn entries(&self) -> [(&MenuItem, &str); 5] {
        [
            (&self.balance, "view_balance"),
            (&self.open, "open_window"),
            (&self.refresh, "check_now"),
            (&self.settings, "settings"),
            (&self.quit, "quit"),
        ]
    }
}

impl TrayHandle {
    /// Redraws the icon and its hover text.
    pub fn draw(&self, status: &Status, theme: &IconTheme) {
        let fill = theme.state_color(status.state);
        let rendered = icon::render(&IconSpec {
            label: &status.label,
            background: fill,
            foreground: icon::readable_on(fill),
            size: 64,
        });

        match tray_icon::Icon::from_rgba(rendered.rgba, rendered.width, rendered.height) {
            Ok(image) => {
                let _ = self.icon.set_icon(Some(image));
            }
            Err(error) => {
                let _ = dsmon_core::storage::log_line(&format!("Icon update failed: {error}"));
            }
        }

        let tooltip = format!("{}\n{}", dsmon_core::APP_NAME, status.tooltip);
        let _ = self.icon.set_tooltip(Some(tooltip));

        // The shell answers with a rectangle only for an icon it really holds,
        // so this is what tells an icon it is holding from one it never took —
        // which is what a registration it refused looks like from here, since
        // the library keeps that refusal to itself. Written whenever the answer
        // changes, so an icon that arrives late is in the log as well.
        static REPORTED: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
        let rect = self.icon.rect();
        let state = if rect.is_some() { 1 } else { 2 };
        if REPORTED.swap(state, std::sync::atomic::Ordering::SeqCst) != state {
            let _ = dsmon_core::storage::log_line(&format!(
                "the tray icon is {}",
                match rect {
                    Some(rect) => format!("at {rect:?}"),
                    None => "not held by the shell".to_owned(),
                }
            ));
        }
    }

    /// Whether the shell is holding the icon.
    ///
    /// The same question the log above answers, for the code that has to decide
    /// whether the tray can be relied on to bring the window back.
    pub fn is_registered(&self) -> bool {
        self.icon.rect().is_some()
    }

    pub fn set_language(&self, lang: &str) {
        for (item, key) in self.items.entries() {
            item.set_text(crate::i18n::tr(lang, key));
        }
        if let Ok(mut stored) = self.lang.lock() {
            *stored = lang.to_owned();
        }
        self.items
            .widget
            .set_text(super::widget_label(lang, self.widget_shown()));
    }

    pub fn set_widget(&self, shown: bool) {
        self.widget
            .store(shown, std::sync::atomic::Ordering::Relaxed);
        let lang = self
            .lang
            .lock()
            .map(|lang| lang.clone())
            .unwrap_or_else(|_| "en".to_owned());
        self.items
            .widget
            .set_text(super::widget_label(&lang, shown));
    }

    fn widget_shown(&self) -> bool {
        self.widget.load(std::sync::atomic::Ordering::Relaxed)
    }
}

/// Registers the tray icon together with its menu.
pub fn spawn(
    lang: &str,
    theme: &IconTheme,
    widget: bool,
    commands: Arc<Mutex<Vec<Command>>>,
    ctx: egui::Context,
) -> Result<TrayHandle, String> {
    let text = |key: &str| crate::i18n::tr(lang, key).to_owned();

    let menu = Menu::new();
    let balance = MenuItem::with_id(ID_BALANCE, text("view_balance"), true, None);
    let open = MenuItem::with_id(ID_OPEN, text("open_window"), true, None);
    let refresh = MenuItem::with_id(ID_REFRESH, text("check_now"), true, None);
    let widget_entry = MenuItem::with_id(ID_WIDGET, super::widget_label(lang, widget), true, None);
    let settings = MenuItem::with_id(ID_SETTINGS, text("settings"), true, None);
    let quit = MenuItem::with_id(ID_QUIT, text("quit"), true, None);

    let separator = tray_icon::menu::PredefinedMenuItem::separator();
    for entry in [
        &balance as &dyn tray_icon::menu::IsMenuItem,
        &open,
        &refresh,
        &separator,
        &widget_entry,
        &settings,
        &quit,
    ] {
        let _ = menu.append(entry);
    }

    let rendered = icon::render(&IconSpec {
        label: "...",
        background: theme.state_color(icon::State::NoData),
        foreground: icon::readable_on(theme.state_color(icon::State::NoData)),
        size: 64,
    });
    let image = tray_icon::Icon::from_rgba(rendered.rgba, rendered.width, rendered.height)
        .map_err(|error| format!("the icon it draws was refused: {error}"))?;

    // A left click shows the reading, so the menu waits for the right button.
    let icon = TrayIconBuilder::new()
        .with_tooltip(dsmon_core::APP_NAME)
        .with_icon(image)
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()
        .map_err(|error| format!("the shell refused an icon: {error}"))?;

    crate::notify::windows::remember_icon(icon.window_handle());
    install_handlers(Arc::clone(&commands), ctx);

    Ok(TrayHandle {
        icon,
        items: Items {
            balance,
            open,
            refresh,
            widget: widget_entry,
            settings,
            quit,
        },
        widget: std::sync::atomic::AtomicBool::new(widget),
        lang: Mutex::new(lang.to_owned()),
    })
}

/// Routes menu picks and clicks into the command queue and wakes the interface.
fn install_handlers(commands: Arc<Mutex<Vec<Command>>>, ctx: egui::Context) {
    let menu_commands = Arc::clone(&commands);
    let menu_ctx = ctx.clone();
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        let command = match event.id.0.as_str() {
            ID_BALANCE => Some(Command::ShowBalance),
            ID_OPEN => Some(Command::OpenWindow),
            ID_REFRESH => Some(Command::Refresh),
            ID_WIDGET => Some(Command::ToggleWidget),
            ID_SETTINGS => Some(Command::OpenSettings),
            ID_QUIT => Some(Command::Quit),
            _ => None,
        };
        if let Some(command) = command {
            push(&menu_commands, command);
            menu_ctx.request_repaint();
        }
    }));

    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = event
        {
            push(&commands, Command::ShowBalance);
            ctx.request_repaint();
        }
    }));
}

fn push(commands: &Arc<Mutex<Vec<Command>>>, command: Command) {
    if let Ok(mut queue) = commands.lock() {
        queue.push(command);
    }
}
