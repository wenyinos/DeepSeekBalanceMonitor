//! The widget's link to the application.
//!
//! The widget reads; it never talks to a provider, opens the database or looks
//! at a key. All it does is ask the local interface for a payload, and when
//! there is no answer it says so instead of showing something made up. The
//! asking happens on this thread so a slow or absent answer cannot stall a
//! frame.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use dsmon_core::widget_api::{self, Payload, PORT};

/// How often the interface is asked while it answers.
const POLL: Duration = Duration::from_secs(2);

/// How often it is tried again while it does not. Slower on purpose: an absent
/// application is the normal case when the widget is started by hand, and
/// hammering a closed port every two seconds buys nothing.
const RETRY: Duration = Duration::from_secs(10);

/// What the widget knows at this moment.
#[derive(Debug, Clone, Default)]
pub struct LinkState {
    /// The last payload that arrived. Kept when the application goes away: it
    /// is still the last thing that was true, and the panel greys it out rather
    /// than throwing away the numbers.
    pub payload: Option<Payload>,
    /// Whether the last attempt was answered.
    pub connected: bool,
    /// When the last attempt was made.
    pub checked: Option<Instant>,
    /// The application answered with a payload version this widget does not
    /// know. The contract asks a client to say so rather than showing whichever
    /// half happens to parse.
    pub mismatched: bool,
}

/// A running link. Dropping it ends the thread.
pub struct Link {
    state: Arc<Mutex<LinkState>>,
    range: Arc<Mutex<u64>>,
    /// Set when the path should be fetched again for a new range. The request
    /// stays `/widget-status?days=`, so changing the range never asks for a
    /// provider poll.
    urgent: Arc<AtomicBool>,
    /// Set when the next attempt should be `/check?days=`, which asks the
    /// application for a poll instead of handing back what it already has.
    check_now: Arc<AtomicBool>,
    /// Wakes the fetching thread out of its wait as soon as one of the flags
    /// above is set or the link is stopped.
    wake: Arc<(Mutex<()>, Condvar)>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Link {
    /// Starts asking, beginning with `range` days of history. The context is
    /// woken whenever an answer arrives, so the panel does not need a short
    /// heartbeat just to notice new readings.
    pub fn start(range: u64, ctx: egui::Context) -> Self {
        let state = Arc::new(Mutex::new(LinkState::default()));
        let days = Arc::new(Mutex::new(range));
        let urgent = Arc::new(AtomicBool::new(false));
        let check_now = Arc::new(AtomicBool::new(false));
        let wake = Arc::new((Mutex::new(()), Condvar::new()));
        let stop = Arc::new(AtomicBool::new(false));

        let thread_state = Arc::clone(&state);
        let thread_range = Arc::clone(&days);
        let thread_urgent = Arc::clone(&urgent);
        let thread_check_now = Arc::clone(&check_now);
        let thread_wake = Arc::clone(&wake);
        let thread_stop = Arc::clone(&stop);
        let thread_ctx = ctx.clone();

        let thread = thread::Builder::new()
            .name("dsmon-widget-link".to_owned())
            .spawn(move || {
                while !thread_stop.load(Ordering::Relaxed) {
                    let check = thread_check_now.swap(false, Ordering::SeqCst);
                    // A range change wakes this loop only to fetch the new
                    // range; it is consumed here so a following wait does not
                    // loop on a stale request.
                    thread_urgent.store(false, Ordering::SeqCst);
                    let days = thread_range.lock().map(|days| *days).unwrap_or(7);
                    let path = if check {
                        format!("/check?days={days}")
                    } else {
                        format!("/widget-status?days={days}")
                    };

                    let answer = widget_api::fetch(PORT, &path);
                    let connected = answer.is_ok();
                    if let Ok(mut state) = thread_state.lock() {
                        state.connected = connected;
                        state.checked = Some(Instant::now());
                        if let Ok(payload) = answer {
                            state.mismatched = payload.version != widget_api::VERSION;
                            state.payload = Some(payload);
                        }
                    }
                    thread_ctx.request_repaint();

                    let wait = if connected { POLL } else { RETRY };
                    let deadline = Instant::now() + wait;
                    let mut guard = thread_wake
                        .0
                        .lock()
                        .unwrap_or_else(|error| error.into_inner());
                    while !thread_stop.load(Ordering::Relaxed)
                        && !thread_urgent.load(Ordering::SeqCst)
                        && !thread_check_now.load(Ordering::SeqCst)
                    {
                        let remaining = deadline.saturating_duration_since(Instant::now());
                        if remaining.is_zero() {
                            break;
                        }
                        let (next, timeout) = thread_wake
                            .1
                            .wait_timeout(guard, remaining)
                            .unwrap_or_else(|error| error.into_inner());
                        guard = next;
                        if timeout.timed_out() {
                            break;
                        }
                    }
                }
            })
            .ok();

        Self {
            state,
            range: days,
            urgent,
            check_now,
            wake,
            stop,
            thread,
        }
    }

    /// The current picture.
    pub fn state(&self) -> LinkState {
        self.state
            .lock()
            .map(|state| state.clone())
            .unwrap_or_default()
    }

    /// Days of history the curve should cover. Asking for a different range
    /// fetches at once rather than at the end of the current wait.
    pub fn range(&self) -> u64 {
        self.range.lock().map(|days| *days).unwrap_or(7)
    }

    pub fn set_range(&self, days: u64) {
        let _wake = self
            .wake
            .0
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Ok(mut range) = self.range.lock() {
            *range = days;
        }
        self.urgent.store(true, Ordering::SeqCst);
        self.wake.1.notify_all();
    }

    /// Asks the application for a poll, then for the reading it produces.
    pub fn check_now(&self) {
        let _wake = self
            .wake
            .0
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        self.check_now.store(true, Ordering::SeqCst);
        self.wake.1.notify_all();
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        let _wake = self
            .wake
            .0
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        self.stop.store(true, Ordering::Relaxed);
        self.wake.1.notify_all();
        drop(_wake);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Starts the application beside the widget.
///
/// The application takes care of the rest itself: it is single-instance, so
/// pressing the button while it already runs only raises the window that is
/// there.
pub fn start_application() -> Result<(), String> {
    spawn_sibling(if cfg!(windows) {
        "dsmon2.exe"
    } else {
        "dsmon2"
    })
}

/// Starts a program that sits in this one's own directory.
///
/// Both the widget and the application are built and installed side by side,
/// so whichever one is running knows where the other is.
pub(crate) fn spawn_sibling(name: &str) -> Result<(), String> {
    let executable = std::env::current_exe()
        .map_err(|error| error.to_string())?
        .parent()
        .map(|directory| directory.join(name))
        .ok_or_else(|| "the program's own directory could not be read".to_owned())?;

    std::process::Command::new(&executable)
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("{}: {error}", executable.display()))
}
