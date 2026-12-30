//! `ScreenCast` portal (ADR 0001, amended by ADR 0005).
//!
//! The daemon tests session handling against a fake portal on a private
//! bus. `examples/capture.rs` exercises the desktop portal by hand.

use std::fmt;
use std::os::fd::OwnedFd;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::task::Poll;
use std::time::{Duration, Instant};

use ashpd::desktop::global_shortcuts::{BindShortcutsOptions, GlobalShortcuts, NewShortcut};
use ashpd::desktop::screencast::{
    CursorMode, OpenPipeWireRemoteOptions, Screencast, SelectSourcesOptions, SourceType,
    StartCastOptions, Stream as CastStream,
};
use ashpd::desktop::{CreateSessionOptions, PersistMode, ResponseError, Session};
use ashpd::zbus::export::futures_core::Stream;
use furikaerukoto_core::log_line;

use furikaerukoto_core::source::Source;

use crate::gst::glib;

/// App ID the portal attributes us to (ADR 0001).
pub const APP_ID: &str = "fyi.yoroi.Furikaerukoto";

/// Why the screen cannot be captured.
#[derive(Debug)]
pub enum PortalError {
    /// `Registry.Register` failed: usually the `.desktop` file is not
    /// installed. No portal session is opened (ADR 0005).
    Register(String),
    /// The `ScreenCast` request failed.
    ScreenCast(String),
    /// The user closed the screen picker without picking.
    Cancelled,
    /// The `GlobalShortcuts` portal is missing, refused, or its session ended.
    Shortcut(String),
    /// The user cancelled the shortcut dialog.
    ShortcutNotConfirmed,
}

impl fmt::Display for PortalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Register(e) => write!(
                f,
                "cannot register app id {APP_ID} with the portal ({e}); \
                 is {APP_ID}.desktop installed?"
            ),
            Self::ScreenCast(e) => write!(f, "screen capture portal failed: {e}"),
            Self::Cancelled => {
                f.write_str("screen capture portal failed: Portal request was cancelled")
            }
            Self::Shortcut(e) => write!(
                f,
                "global shortcut portal unavailable ({e}); bind `furikaerukoto save` \
                 to a key in your desktop's shortcut settings instead"
            ),
            Self::ShortcutNotConfirmed => f.write_str(
                "the save shortcut was not confirmed; stop and start recording to be asked again, \
                 or bind `furikaerukoto save` to a key in your desktop's shortcut settings",
            ),
        }
    }
}

impl std::error::Error for PortalError {}

/// Proof that the app ID was registered with the portal on ashpd's shared
/// connection (ADR 0005). Only [`open_screencast`] creates one.
#[derive(Debug, Clone, Copy)]
pub struct Registered(());

/// An open `ScreenCast` session with its `PipeWire` stream. Dropping it closes
/// the session in the background, so that never waits for the portal.
pub struct ScreenCast {
    /// `PipeWire` remote; keep it open while capturing.
    pub fd: OwnedFd,
    /// `PipeWire` node id of the monitor stream.
    pub node: u32,
    /// The recorded screen, as the portal describes it (ADR 0029).
    pub source: Source,
    /// Token to restore this selection without a dialog; store it (#14).
    pub restore_token: Option<String>,
    /// The app ID was registered before this session was opened.
    pub registered: Registered,
    /// `None` once it is being closed.
    session: Option<Session<Screencast>>,
}

impl ScreenCast {
    /// Closes the portal session and waits until the portal has done so, at
    /// most `timeout`: a portal can hang.
    pub fn close(mut self, timeout: Duration) {
        let closed = self.close_in_background();
        if closed.recv_timeout(timeout) == Err(RecvTimeoutError::Timeout) {
            log_line!("furikaerukoto: the portal has not closed the screen cast yet");
        }
    }

    /// Closes the session, if it is open, on a thread of its own. The
    /// receiver hears when that is over.
    fn close_in_background(&mut self) -> Receiver<()> {
        let (done, closed) = mpsc::channel();
        if let Some(session) = self.session.take() {
            let close = move || {
                let _ = glib::MainContext::new().block_on(session.close());
                let _ = done.send(());
            };
            // Unlike `thread::spawn` this doesn't panic, which a drop must
            // not. Without a thread the session ends with the process.
            let _ = std::thread::Builder::new().spawn(close);
        }
        closed
    }
}

impl Drop for ScreenCast {
    fn drop(&mut self) {
        self.close_in_background();
    }
}

/// Set once `Registry.Register` succeeded on ashpd's shared connection,
/// which lives as long as the process.
static REGISTERED: AtomicBool = AtomicBool::new(false);

/// Runs `register` unless an earlier call succeeded (`done`). The portal
/// accepts one registration per connection and rejects a second one with
/// "Connection already associated with an application ID", so every start
/// after the first (ADR 0014) must skip it. A failed registration is tried
/// again on the next call.
async fn register_once<F, Fut>(done: &AtomicBool, register: F) -> Result<(), String>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<(), String>>,
{
    if done.load(Ordering::SeqCst) {
        return Ok(());
    }
    register().await?;
    done.store(true, Ordering::SeqCst);
    Ok(())
}

/// How long to wait for the portal to close a failed pick's session.
const FAILED_PICK_CLOSE: Duration = Duration::from_secs(2);

/// Registers the app ID (once per process), then opens a `ScreenCast` session for one monitor with
/// the cursor embedded, persisted until revoked (`persist_mode = 2`).
/// Shows the portal dialog unless `restore_token` is accepted. Another
/// screen cast may be open meanwhile; it is not affected.
///
/// # Errors
/// [`PortalError::Register`] before any portal call if registration fails;
/// [`PortalError::Cancelled`] if the user closes the dialog;
/// [`PortalError::ScreenCast`] if the request fails.
pub fn open_screencast(restore_token: Option<&str>) -> Result<ScreenCast, PortalError> {
    glib::MainContext::new().block_on(async {
        register_once(&REGISTERED, || async {
            let app_id = APP_ID.parse().map_err(|e: ashpd::Error| e.to_string())?;
            ashpd::register_host_app(app_id)
                .await
                .map_err(|e| e.to_string())
        })
        .await
        .map_err(PortalError::Register)?;
        let cast = |e: ashpd::Error| screencast_error(&e);
        let proxy = Screencast::new().await.map_err(cast)?;
        let session = proxy
            .create_session(CreateSessionOptions::default())
            .await
            .map_err(cast)?;
        // A failed session is closed at once: the daemon lives on, and with
        // it the connection that would keep the session open.
        match pick(&proxy, &session, restore_token).await {
            Ok((fd, stream, restore_token)) => Ok(ScreenCast {
                fd,
                node: stream.pipe_wire_node_id(),
                source: Source {
                    position: stream.position(),
                    size: stream.size(),
                    mapping_id: stream.mapping_id().map(str::to_owned),
                },
                restore_token,
                registered: Registered(()),
                session: Some(session),
            }),
            Err(e) => {
                // A missing Close reply must not keep the recorder starting
                // or tie up the picker. Always return the original error.
                let _ = glib::future_with_timeout(FAILED_PICK_CLOSE, session.close()).await;
                Err(e)
            }
        }
    })
}

/// Lets the user pick a screen for `session`, or restores the one
/// `restore_token` stands for. Returns the `PipeWire` remote, the stream and
/// the new token.
async fn pick(
    proxy: &Screencast,
    session: &Session<Screencast>,
    restore_token: Option<&str>,
) -> Result<(OwnedFd, CastStream, Option<String>), PortalError> {
    let cast = |e: ashpd::Error| screencast_error(&e);
    proxy
        .select_sources(
            session,
            SelectSourcesOptions::default()
                .set_cursor_mode(CursorMode::EMBEDDED)
                .set_sources(SourceType::MONITOR)
                .set_multiple(false)
                .set_persist_mode(PersistMode::ExplicitlyRevoked)
                .set_restore_token(restore_token),
        )
        .await
        .map_err(cast)?
        .response()
        .map_err(cast)?;
    let streams = proxy
        .start(session, None, StartCastOptions::default())
        .await
        .map_err(cast)?
        .response()
        .map_err(cast)?;
    let stream = streams
        .streams()
        .first()
        .cloned()
        .ok_or_else(|| PortalError::ScreenCast("portal returned no stream".into()))?;
    let fd = proxy
        .open_pipe_wire_remote(session, OpenPipeWireRemoteOptions::default())
        .await
        .map_err(cast)?;
    Ok((fd, stream, streams.restore_token().map(str::to_owned)))
}

/// A `ScreenCast` failure in words that point to the likely cause.
/// The part before the first `;` is the short form the tray shows.
fn screencast_error(e: &ashpd::Error) -> PortalError {
    PortalError::ScreenCast(match e {
        ashpd::Error::Response(ResponseError::Cancelled) => return PortalError::Cancelled,
        // #90: a portal left over from another desktop session routes the
        // request to that desktop's backend, which refuses.
        ashpd::Error::Response(ResponseError::Other) => {
            "the portal refused without a reason; if you switched desktops since login, \
             xdg-desktop-portal may still use the old desktop's backend: run \
             `systemctl --user restart xdg-desktop-portal`, then start recording again"
                .to_owned()
        }
        ashpd::Error::PortalNotFound(_) => {
            "no screen capture portal; install xdg-desktop-portal and your desktop's \
             portal backend"
                .to_owned()
        }
        e => e.to_string(),
    })
}

/// Shortcut id, stable across versions: the desktop keeps the user's key
/// for it.
pub const SAVE_SHORTCUT: &str = "save-clip";

/// The key suggested on first bind (spike #6). The desktop may ask the
/// user and lets them change it later.
pub const SAVE_SHORTCUT_TRIGGER: &str = "CTRL+SHIFT+F9";

/// Presses closer together than this are one save: holding the key or a
/// double press would otherwise write near-identical clips.
pub const PRESS_GAP: Duration = Duration::from_millis(500);

/// Drops presses within a gap of the last accepted one.
#[derive(Debug)]
pub struct Debounce {
    gap: Duration,
    last: Option<Instant>,
}

impl Debounce {
    /// Nothing accepted yet.
    #[must_use]
    pub fn new(gap: Duration) -> Self {
        Self { gap, last: None }
    }

    /// Whether a press at `now` should save.
    pub fn accept(&mut self, now: Instant) -> bool {
        if self
            .last
            .is_some_and(|last| now.saturating_duration_since(last) < self.gap)
        {
            return false;
        }
        self.last = Some(now);
        true
    }
}

/// Binds the save shortcut through the `GlobalShortcuts` portal and calls
/// `on_save` on every press (debounced, [`PRESS_GAP`]) until the portal
/// closes the session. Blocks the calling thread.
///
/// Takes [`Registered`] (from an open [`ScreenCast`]) as proof that the
/// app ID is registered on ashpd's shared connection, which this call uses
/// too (ADR 0005): without it the shortcut would land under the wrong app.
///
/// # Errors
/// [`PortalError::ShortcutNotConfirmed`] if the user cancels the dialog;
/// [`PortalError::Shortcut`] if the portal is missing or refuses, or when
/// the session is closed.
pub fn run_save_shortcut(
    _registered: Registered,
    mut on_save: impl FnMut(),
) -> Result<(), PortalError> {
    glib::MainContext::new().block_on(async {
        let err = |e: ashpd::Error| PortalError::Shortcut(e.to_string());
        let proxy = GlobalShortcuts::new().await.map_err(err)?;
        let session = proxy
            .create_session(CreateSessionOptions::default())
            .await
            .map_err(err)?;
        let bound = match proxy
            .bind_shortcuts(
                &session,
                &[
                    NewShortcut::new(SAVE_SHORTCUT, "Save the replay buffer as a clip")
                        .preferred_trigger(SAVE_SHORTCUT_TRIGGER),
                ],
                None,
                BindShortcutsOptions::default(),
            )
            .await
            .map_err(err)?
            .response()
        {
            Ok(bound) => bound,
            Err(ashpd::Error::Response(ResponseError::Cancelled)) => {
                return Err(PortalError::ShortcutNotConfirmed);
            }
            Err(e) => return Err(err(e)),
        };
        match bound.shortcuts().iter().find(|s| s.id() == SAVE_SHORTCUT) {
            Some(s) if !s.trigger_description().is_empty() => log_line!(
                "furikaerukoto: save shortcut bound to {}",
                s.trigger_description()
            ),
            Some(_) => log_line!(
                "furikaerukoto: save shortcut registered without a key ({SAVE_SHORTCUT_TRIGGER} \
                 may be taken); assign one in your desktop's shortcut settings"
            ),
            None => log_line!(
                "furikaerukoto: the portal did not bind the save shortcut; bind \
                 `furikaerukoto save` to a key in your desktop's shortcut settings"
            ),
        }
        let mut activated = std::pin::pin!(proxy.receive_activated().await.map_err(err)?);
        let mut closed = std::pin::pin!(session.receive_closed().await.map_err(err)?);
        let mut debounce = Debounce::new(PRESS_GAP);
        loop {
            // Whichever comes first: a press, or the portal closing the
            // session (backend restart, permission revoked).
            let next = std::future::poll_fn(|cx| {
                if closed.as_mut().poll_next(cx).is_ready() {
                    return Poll::Ready(None);
                }
                activated.as_mut().poll_next(cx).map(|a| a.map(Some))
            })
            .await;
            match next {
                Some(Some(a)) if a.shortcut_id() == SAVE_SHORTCUT => {
                    if debounce.accept(Instant::now()) {
                        on_save();
                    }
                }
                Some(Some(_)) => {}
                Some(None) | None => break,
            }
        }
        Err(PortalError::Shortcut(
            "the portal closed the shortcut session; stop and start recording to bind the \
             hotkey again"
                .into(),
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::atomic::AtomicUsize;

    fn block<T>(f: impl std::future::Future<Output = T>) -> T {
        glib::MainContext::new().block_on(f)
    }

    /// A registration that counts its calls and returns `result`.
    fn counting(
        calls: &AtomicUsize,
        result: Result<(), String>,
    ) -> impl FnOnce() -> std::future::Ready<Result<(), String>> + '_ {
        move || {
            calls.fetch_add(1, Ordering::SeqCst);
            std::future::ready(result)
        }
    }

    /// #90: after switching desktops without a reboot, xdg-desktop-portal
    /// kept the old desktop's backend and refused with no information.
    #[test]
    fn a_refusal_without_a_reason_points_at_the_portal() {
        let e = screencast_error(&ashpd::Error::Response(ResponseError::Other));
        let text = e.to_string();
        let (first, rest) = text.split_once(';').expect("short part; hint");
        assert_eq!(
            first,
            "screen capture portal failed: the portal refused without a reason"
        );
        assert!(
            rest.contains("systemctl --user restart xdg-desktop-portal"),
            "{text}"
        );
    }

    #[test]
    fn a_missing_screencast_portal_says_what_to_install() {
        let name = "org.freedesktop.portal.ScreenCast".try_into().unwrap();
        let text = screencast_error(&ashpd::Error::PortalNotFound(name)).to_string();
        assert!(text.contains("no screen capture portal"), "{text}");
        assert!(text.contains("xdg-desktop-portal"), "{text}");
    }

    #[test]
    fn other_portal_errors_keep_their_words() {
        let text = screencast_error(&ashpd::Error::Response(ResponseError::Cancelled)).to_string();
        assert_eq!(
            text,
            "screen capture portal failed: Portal request was cancelled"
        );
    }

    /// The portal accepts `Register` once per connection; a second start
    /// on the same (process-wide) connection must not register again.
    #[test]
    fn registers_only_once_after_success() {
        let done = AtomicBool::new(false);
        let calls = AtomicUsize::new(0);
        assert_eq!(
            block(register_once(&done, counting(&calls, Ok(())))),
            Ok(())
        );
        let before = calls.load(Ordering::SeqCst);
        assert_eq!(
            block(register_once(
                &done,
                || -> std::future::Ready<Result<(), String>> { panic!("registered twice") }
            )),
            Ok(())
        );
        assert_eq!(calls.load(Ordering::SeqCst), before);
    }

    #[test]
    fn a_failed_registration_is_tried_again() {
        let done = AtomicBool::new(false);
        let calls = AtomicUsize::new(0);
        assert_eq!(
            block(register_once(&done, counting(&calls, Err("no app".into())))),
            Err("no app".to_owned())
        );
        assert_eq!(
            block(register_once(&done, counting(&calls, Ok(())))),
            Ok(())
        );
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn missing_shortcut_portal_names_the_fallback() {
        let e = PortalError::Shortcut("org.freedesktop.portal.GlobalShortcuts not found".into());
        assert_eq!(
            e.to_string(),
            "global shortcut portal unavailable (org.freedesktop.portal.GlobalShortcuts not found); \
             bind `furikaerukoto save` to a key in your desktop's shortcut settings instead"
        );
    }

    #[test]
    fn cancelled_dialog_says_how_to_get_it_back() {
        assert_eq!(
            PortalError::ShortcutNotConfirmed.to_string(),
            "the save shortcut was not confirmed; stop and start recording to be asked again, \
             or bind `furikaerukoto save` to a key in your desktop's shortcut settings"
        );
    }

    #[test]
    fn presses_within_the_gap_are_one_save() {
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let mut d = Debounce::new(ms(500));
        assert!(d.accept(t0));
        assert!(!d.accept(t0 + ms(100)));
        assert!(!d.accept(t0 + ms(499)));
        assert!(d.accept(t0 + ms(500)));
        // Measured from the last accepted press, not the last ignored one.
        assert!(!d.accept(t0 + ms(900)));
        assert!(d.accept(t0 + ms(1000)));
    }
}
