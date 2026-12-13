//! ScreenCast portal (ADR 0001, amended by ADR 0005).
//!
//! System boundary: needs a running xdg-desktop-portal, so it is verified by
//! hand (`examples/capture.rs`), not in CI.

use std::fmt;
use std::os::fd::OwnedFd;

use ashpd::desktop::screencast::{CursorMode, Screencast, SelectSourcesOptions, SourceType};
use ashpd::desktop::{CreateSessionOptions, PersistMode, Session};

use crate::gst::glib;

/// App ID the portal attributes us to (ADR 0001).
pub const APP_ID: &str = "fyi.yoroi.Furikaerukoto";

/// Why the screen cannot be captured.
#[derive(Debug)]
pub enum PortalError {
    /// `Registry.Register` failed: usually the `.desktop` file is not
    /// installed. No portal session is opened (ADR 0005).
    Register(String),
    /// The ScreenCast request failed or was cancelled.
    ScreenCast(String),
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
        }
    }
}

impl std::error::Error for PortalError {}

/// An open ScreenCast session with its PipeWire stream.
pub struct ScreenCast {
    /// PipeWire remote; keep it open while capturing.
    pub fd: OwnedFd,
    /// PipeWire node id of the monitor stream.
    pub node: u32,
    /// Stream size, if the portal reports it.
    pub size: Option<(i32, i32)>,
    /// Token to restore this selection without a dialog; store it (#14).
    pub restore_token: Option<String>,
    session: Session<Screencast>,
}

impl ScreenCast {
    /// Closes the portal session.
    pub fn close(self) {
        let _ = glib::MainContext::new().block_on(self.session.close());
    }
}

/// Registers the app ID, then opens a ScreenCast session for one monitor with
/// the cursor embedded, persisted until revoked (`persist_mode = 2`).
/// Shows the portal dialog unless `restore_token` is accepted.
///
/// # Errors
/// [`PortalError::Register`] before any portal call if registration fails;
/// [`PortalError::ScreenCast`] if the request fails or is cancelled.
pub fn open_screencast(restore_token: Option<&str>) -> Result<ScreenCast, PortalError> {
    glib::MainContext::new().block_on(async {
        let app_id = APP_ID
            .parse()
            .map_err(|e: ashpd::Error| PortalError::Register(e.to_string()))?;
        ashpd::register_host_app(app_id)
            .await
            .map_err(|e| PortalError::Register(e.to_string()))?;
        let cast = |e: ashpd::Error| PortalError::ScreenCast(e.to_string());
        let proxy = Screencast::new().await.map_err(cast)?;
        let session = proxy
            .create_session(CreateSessionOptions::default())
            .await
            .map_err(cast)?;
        proxy
            .select_sources(
                &session,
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
            .start(&session, None, Default::default())
            .await
            .map_err(cast)?
            .response()
            .map_err(cast)?;
        let stream = streams
            .streams()
            .first()
            .ok_or_else(|| PortalError::ScreenCast("portal returned no stream".into()))?;
        let (node, size) = (stream.pipe_wire_node_id(), stream.size());
        let restore_token = streams.restore_token().map(str::to_owned);
        let fd = proxy
            .open_pipe_wire_remote(&session, Default::default())
            .await
            .map_err(cast)?;
        Ok(ScreenCast {
            fd,
            node,
            size,
            restore_token,
            session,
        })
    })
}
