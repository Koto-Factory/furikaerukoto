//! What a process of `furikaerukoto-ui` is, from its command line.

use std::sync::OnceLock;

use furikaerukoto_core::config::ColorScheme;

/// How the window was started.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[allow(clippy::struct_excessive_bools)] // command-line flags
pub struct Mode {
    /// `--demo`: the "now" tab and the library show samples.
    pub demo: bool,
    /// `--demo-popup`: show the save popup preview instead of the window.
    pub demo_popup: bool,
    /// `--background`: the app starts in the tray, without its window
    /// (autostart, ADR 0014).
    pub background: bool,
    /// `--window`: this process is the window, started by the app
    /// (ADR 0015).
    pub window: bool,
    /// `--screenshot PATH`: render, save a PNG to `PATH` and quit (run with
    /// `QT_QPA_PLATFORM=offscreen` to need no display).
    pub screenshot: Option<String>,
    /// `--tab NAME`: the tab shown first, as an index into [`TABS`].
    pub tab: i32,
    /// `--scheme NAME`: these colours, whatever the config says.
    pub scheme: Option<ColorScheme>,
}

/// The names `--tab` takes, in the order of the header.
const TABS: [&str; 3] = ["now", "clips", "settings"];

/// What a process of `furikaerukoto-ui` is (ADRs 0014 and 0015).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// The resident app: tray, save popup, single-instance name.
    App {
        /// Open the window right away (not for autostart).
        show_window: bool,
    },
    /// The window process. Also every demo and screenshot run, which
    /// stand alone.
    Window,
    /// `--demo-popup`: the popup preview.
    PopupPreview,
}

static MODE: OnceLock<Mode> = OnceLock::new();

impl Mode {
    /// Reads the flags; unknown arguments are an error.
    ///
    /// # Errors
    /// The first argument that is not a known flag.
    pub fn from_args(args: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let mut mode = Self::default();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--demo" => mode.demo = true,
                "--demo-popup" => mode.demo_popup = true,
                "--background" => mode.background = true,
                "--window" => mode.window = true,
                "--screenshot" => mode.screenshot = Some(args.next().ok_or(arg)?),
                "--tab" => {
                    let name = args.next().ok_or(arg)?;
                    let tab = (0..).zip(TABS).find(|(_, t)| *t == name);
                    mode.tab = tab.ok_or(name)?.0;
                }
                "--scheme" => {
                    let id = args.next().ok_or(arg)?;
                    mode.scheme = Some(ColorScheme::from_id(&id).ok_or(id)?);
                }
                _ => return Err(arg),
            }
        }
        Ok(mode)
    }

    /// Sets the mode for this process; the first call wins.
    pub fn install(self) {
        let _ = MODE.set(self);
    }

    /// What this process is.
    #[must_use]
    pub fn role(&self) -> Role {
        if self.demo_popup {
            Role::PopupPreview
        } else if self.window || self.demo || self.screenshot.is_some() {
            Role::Window
        } else {
            Role::App {
                show_window: !self.background,
            }
        }
    }

    /// The mode [`Mode::install`] set, or the default.
    #[must_use]
    pub fn current() -> Self {
        MODE.get().cloned().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles() {
        let role = |a: &[&str]| {
            Mode::from_args(a.iter().map(|&s| s.to_owned()))
                .unwrap()
                .role()
        };
        assert_eq!(role(&[]), Role::App { show_window: true });
        assert_eq!(role(&["--background"]), Role::App { show_window: false });
        assert_eq!(role(&["--window"]), Role::Window);
        // Demos and screenshots stand alone: no tray, no daemon start.
        assert_eq!(role(&["--demo"]), Role::Window);
        assert_eq!(role(&["--screenshot", "/tmp/a.png"]), Role::Window);
        assert_eq!(role(&["--demo-popup"]), Role::PopupPreview);
    }

    #[test]
    fn flags() {
        let args = |a: &[&str]| Mode::from_args(a.iter().map(|&s| s.to_owned()));
        assert_eq!(args(&[]), Ok(Mode::default()));
        assert_eq!(
            args(&["--demo", "--demo-popup"]),
            Ok(Mode {
                demo: true,
                demo_popup: true,
                ..Mode::default()
            })
        );
        assert_eq!(
            args(&["--background"]),
            Ok(Mode {
                background: true,
                ..Mode::default()
            })
        );
        assert_eq!(
            args(&["--window"]),
            Ok(Mode {
                window: true,
                ..Mode::default()
            })
        );
        // The popup process is gone (ADR 0014).
        assert_eq!(args(&["--popup"]), Err("--popup".to_owned()));
        assert_eq!(args(&["--demo", "-x"]), Err("-x".to_owned()));
        assert_eq!(
            args(&["--screenshot", "/tmp/a.png", "--demo"]),
            Ok(Mode {
                demo: true,
                screenshot: Some("/tmp/a.png".to_owned()),
                ..Mode::default()
            })
        );
        assert_eq!(args(&["--screenshot"]), Err("--screenshot".to_owned()));
        assert_eq!(args(&["--tab", "clips"]).unwrap().tab, 1);
        assert_eq!(args(&["--demo"]).unwrap().tab, 0);
        assert_eq!(args(&["--tab", "trim"]), Err("trim".to_owned()));
        assert_eq!(args(&["--tab"]), Err("--tab".to_owned()));
        assert_eq!(
            args(&["--scheme", "mono"]).unwrap().scheme,
            Some(ColorScheme::Mono)
        );
        assert_eq!(args(&["--scheme", "pink"]), Err("pink".to_owned()));
        assert_eq!(args(&["--scheme"]), Err("--scheme".to_owned()));
    }
}
