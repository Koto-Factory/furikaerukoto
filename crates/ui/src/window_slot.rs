//! What the app does with its window process (ADR 0015). No Qt and no
//! processes here: the app feeds requests in and carries out the action.
//!
//! The window runs in a child process; the app only knows whether one runs,
//! whether it was asked to close, and whether the desktop has a tray.

/// Something that happened to the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    /// `App1.Activate()` (a second launch) or "Open furikaerukoto".
    Activate,
    /// Left click on the tray icon: open, or close an open window.
    Toggle,
    /// The window process exited (closed or crashed).
    WindowExited,
    /// Quit from the tray, the window or `App1.Quit()`.
    Quit,
}

/// What the app must do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Start the window process.
    Spawn,
    /// Ask the running window to come to the front (`Window1.Raise`).
    Raise,
    /// End the window process (`SIGTERM`).
    Terminate,
    /// End the window process, then quit once it has exited.
    TerminateThenQuit,
    /// Quit the app now.
    Quit,
    /// Nothing to do.
    Nothing,
}

/// The window process, as far as the app knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Window {
    /// None runs.
    Closed,
    /// One runs.
    Open,
    /// It was told to end and has not exited yet. `reopen`: opened again
    /// meanwhile, so start a new one after the exit.
    Closing { reopen: bool },
}

/// The app's view of its window process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowSlot {
    window: Window,
    /// The desktop shows our tray icon.
    tray: bool,
    quitting: bool,
}

impl WindowSlot {
    /// No window yet. `tray`: the desktop shows our tray icon; without it
    /// the window is the only surface, and closing it quits.
    #[must_use]
    pub fn new(tray: bool) -> Self {
        Self {
            window: Window::Closed,
            tray,
            quitting: false,
        }
    }

    pub fn quitting(self) -> bool {
        self.quitting
    }

    /// The tray came up after the app (ADR 0018): closing the window
    /// returns to it from now on.
    pub fn tray_appeared(&mut self) {
        self.tray = true;
    }

    /// Whether a window process runs.
    #[cfg(test)]
    #[must_use]
    pub fn running(self) -> bool {
        self.window != Window::Closed
    }

    /// Applies `request` and returns what to do.
    pub fn handle(&mut self, request: Request) -> Action {
        if self.quitting && request != Request::WindowExited {
            return Action::Nothing;
        }
        match (request, self.window) {
            (Request::Activate | Request::Toggle, Window::Closed) => {
                self.window = Window::Open;
                Action::Spawn
            }
            (Request::Activate, Window::Open) => Action::Raise,
            (Request::Activate, Window::Closing { .. }) => {
                self.window = Window::Closing { reopen: true };
                Action::Nothing
            }
            (Request::Toggle, Window::Open) => {
                self.window = Window::Closing { reopen: false };
                Action::Terminate
            }
            (Request::Toggle, Window::Closing { .. }) => Action::Nothing,
            (Request::WindowExited, window) => {
                let reopen = matches!(window, Window::Closing { reopen: true });
                self.window = Window::Closed;
                if self.quitting || !self.tray {
                    self.quitting = true;
                    Action::Quit
                } else if reopen {
                    self.window = Window::Open;
                    Action::Spawn
                } else {
                    Action::Nothing
                }
            }
            (Request::Quit, window) => {
                self.quitting = true;
                match window {
                    Window::Closed => Action::Quit,
                    Window::Closing { .. } => Action::Nothing,
                    Window::Open => Action::TerminateThenQuit,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(tray: bool) -> WindowSlot {
        let mut s = WindowSlot::new(tray);
        assert_eq!(s.handle(Request::Activate), Action::Spawn);
        s
    }

    #[test]
    fn activate_opens_the_window_once_then_raises_it() {
        let mut s = WindowSlot::new(true);
        assert!(!s.running());
        assert_eq!(s.handle(Request::Activate), Action::Spawn);
        assert!(s.running());
        assert_eq!(s.handle(Request::Activate), Action::Raise);
    }

    #[test]
    fn toggle_opens_and_closes() {
        let mut s = WindowSlot::new(true);
        assert_eq!(s.handle(Request::Toggle), Action::Spawn);
        assert_eq!(s.handle(Request::Toggle), Action::Terminate);
        assert_eq!(s.handle(Request::WindowExited), Action::Nothing);
        assert!(!s.running());
        assert_eq!(s.handle(Request::Toggle), Action::Spawn);
    }

    #[test]
    fn toggle_while_closing_does_nothing() {
        let mut s = open(true);
        assert_eq!(s.handle(Request::Toggle), Action::Terminate);
        assert_eq!(s.handle(Request::Toggle), Action::Nothing);
    }

    #[test]
    fn activate_while_closing_reopens_after_the_exit() {
        let mut s = open(true);
        assert_eq!(s.handle(Request::Toggle), Action::Terminate);
        assert_eq!(s.handle(Request::Activate), Action::Nothing);
        assert_eq!(s.handle(Request::WindowExited), Action::Spawn);
        assert!(s.running());
    }

    #[test]
    fn closing_the_window_keeps_the_app_with_a_tray() {
        let mut s = open(true);
        assert_eq!(s.handle(Request::WindowExited), Action::Nothing);
        assert!(!s.running());
    }

    #[test]
    fn without_a_tray_closing_the_window_quits() {
        let mut s = open(false);
        assert_eq!(s.handle(Request::WindowExited), Action::Quit);
    }

    #[test]
    fn a_tray_that_comes_later_keeps_the_app() {
        // At login the app can be up before the tray (ADR 0018).
        let mut s = open(false);
        s.tray_appeared();
        assert_eq!(s.handle(Request::WindowExited), Action::Nothing);
        assert_eq!(s.handle(Request::Toggle), Action::Spawn);
    }

    #[test]
    fn quit_without_a_window_quits_now() {
        let mut s = WindowSlot::new(true);
        assert_eq!(s.handle(Request::Quit), Action::Quit);
    }

    #[test]
    fn quit_with_a_window_ends_it_first() {
        let mut s = open(true);
        assert_eq!(s.handle(Request::Quit), Action::TerminateThenQuit);
        // Nothing reopens it while quitting.
        assert_eq!(s.handle(Request::Activate), Action::Nothing);
        assert_eq!(s.handle(Request::Toggle), Action::Nothing);
        assert_eq!(s.handle(Request::WindowExited), Action::Quit);
    }

    #[test]
    fn quit_while_closing_waits_for_the_exit() {
        let mut s = open(true);
        assert_eq!(s.handle(Request::Toggle), Action::Terminate);
        assert_eq!(s.handle(Request::Quit), Action::Nothing);
        assert_eq!(s.handle(Request::WindowExited), Action::Quit);
    }

    #[test]
    fn a_crashed_window_can_be_opened_again() {
        let mut s = open(true);
        assert_eq!(s.handle(Request::WindowExited), Action::Nothing);
        assert_eq!(s.handle(Request::Activate), Action::Spawn);
    }
}
