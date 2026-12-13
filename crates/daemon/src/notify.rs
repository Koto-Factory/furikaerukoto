//! Desktop notifications (#19) through `org.freedesktop.Notifications`.
//! Failing to notify is never fatal; callers log the error.

use std::collections::HashMap;

use zbus::Connection;
use zbus::Variant;

/// Something the user should hear about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    /// A clip was saved at this path.
    Saved(String),
    /// A save failed, with the reason.
    SaveFailed(String),
    /// Capture stopped (`State` → `error`), with `LastError`.
    CaptureStopped(String),
}

impl Notice {
    /// Summary and body of the notification.
    #[must_use]
    pub fn text(&self) -> (&'static str, &str) {
        match self {
            Self::Saved(path) => ("Clip saved", path),
            Self::SaveFailed(reason) => ("Saving the clip failed", reason),
            Self::CaptureStopped(reason) => ("Replay recording stopped", reason),
        }
    }

    /// Failures stay until dismissed; a saved clip is transient.
    fn urgency(&self) -> u8 {
        match self {
            Self::Saved(_) => 1,
            Self::SaveFailed(_) | Self::CaptureStopped(_) => 2,
        }
    }
}

/// Sends `notice` on `conn` (the session bus).
///
/// # Errors
/// If there is no notification server or it refuses.
pub async fn send(conn: &Connection, notice: &Notice) -> zbus::Result<u32> {
    let (summary, body) = notice.text();
    let mut hints: HashMap<&str, Variant<'_>> = HashMap::new();
    hints.insert("desktop-entry", Variant::from("fyi.yoroi.Furikaerukoto"));
    hints.insert("urgency", Variant::from(notice.urgency()));
    let reply = conn
        .call_method(
            Some("org.freedesktop.Notifications"),
            "/org/freedesktop/Notifications",
            Some("org.freedesktop.Notifications"),
            "Notify",
            &(
                "furikaerukoto",
                0u32,
                "media-record",
                summary,
                body,
                Vec::<&str>::new(),
                hints,
                -1i32,
            ),
        )
        .await?;
    reply.body().deserialize::<u32>()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts() {
        assert_eq!(
            Notice::Saved("/c/a.mp4".into()).text(),
            ("Clip saved", "/c/a.mp4")
        );
        assert_eq!(
            Notice::SaveFailed("disk full".into()).text(),
            ("Saving the clip failed", "disk full")
        );
        assert_eq!(
            Notice::CaptureStopped("stream ended".into()).text(),
            ("Replay recording stopped", "stream ended")
        );
    }

    #[test]
    fn failures_are_critical_saves_normal() {
        assert_eq!(Notice::Saved(String::new()).urgency(), 1);
        assert_eq!(Notice::SaveFailed(String::new()).urgency(), 2);
        assert_eq!(Notice::CaptureStopped(String::new()).urgency(), 2);
    }
}
