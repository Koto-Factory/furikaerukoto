//! "show in folder" (#69): asks the file manager to open the clip's folder
//! with the clip selected, through `org.freedesktop.FileManager1.ShowItems`
//! (Dolphin, Nautilus, Nemo, Thunar implement it).

use std::path::Path;

use zbus::{Connection, proxy};

#[proxy(
    interface = "org.freedesktop.FileManager1",
    default_service = "org.freedesktop.FileManager1",
    default_path = "/org/freedesktop/FileManager1"
)]
trait FileManager1 {
    fn show_items(&self, uris: &[&str], startup_id: &str) -> zbus::Result<()>;
}

/// `file://` URI of an absolute path: every byte except unreserved
/// characters and `/` is percent-encoded (RFC 3986, RFC 8089).
#[must_use]
pub fn file_uri(path: &Path) -> String {
    format!("file://{}", percent_encode(path))
}

/// `path` with every byte except unreserved characters and `/`
/// percent-encoded, as file URIs and `.trashinfo` files need.
#[must_use]
pub fn percent_encode(path: &Path) -> String {
    use std::fmt::Write as _;
    use std::os::unix::ffi::OsStrExt as _;

    let mut uri = String::new();
    for &b in path.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'/') {
            uri.push(char::from(b));
        } else {
            let _ = write!(uri, "%{b:02X}");
        }
    }
    uri
}

/// Shows `path` selected in the file manager.
///
/// # Errors
/// If no file manager offers the interface or the call fails.
pub async fn show_item(conn: &Connection, path: &Path) -> zbus::Result<()> {
    let proxy = FileManager1Proxy::new(conn).await?;
    proxy.show_items(&[file_uri(path).as_str()], "").await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    use crate::test_bus::PrivateBus;

    #[test]
    fn file_uris_are_percent_encoded() {
        assert_eq!(file_uri(Path::new("/c/a.mp4")), "file:///c/a.mp4");
        assert_eq!(
            file_uri(Path::new("/home/d/Videos/Clips/boss fight #2 (100%).mp4")),
            "file:///home/d/Videos/Clips/boss%20fight%20%232%20%28100%25%29.mp4"
        );
        assert_eq!(
            file_uri(Path::new("/v/ビデオ/a-b_c.~d.mp4")),
            "file:///v/%E3%83%93%E3%83%87%E3%82%AA/a-b_c.~d.mp4"
        );
    }

    /// Records what `ShowItems` was called with.
    struct FakeFileManager(mpsc::Sender<(Vec<String>, String)>);

    #[zbus::interface(name = "org.freedesktop.FileManager1")]
    impl FakeFileManager {
        fn show_items(&self, uris: Vec<String>, startup_id: String) {
            let _ = self.0.send((uris, startup_id));
        }
    }

    #[test]
    fn asks_the_file_manager_to_show_the_clip() {
        let Some(bus) = PrivateBus::start() else {
            return;
        };
        let (send, calls) = mpsc::channel();
        let _fm = zbus::block_on(
            zbus::connection::Builder::address(bus.address.as_str())
                .name("org.freedesktop.FileManager1")
                .serve_at("/org/freedesktop/FileManager1", FakeFileManager(send))
                .build(),
        )
        .unwrap();
        let conn = bus.connect();
        zbus::block_on(show_item(&conn, Path::new("/c/boss fight.mp4"))).unwrap();
        assert_eq!(
            calls.recv_timeout(Duration::from_secs(10)).unwrap(),
            (vec!["file:///c/boss%20fight.mp4".to_owned()], String::new())
        );
    }

    #[test]
    fn without_a_file_manager_it_is_an_error() {
        let Some(bus) = PrivateBus::start() else {
            return;
        };
        let conn = bus.connect();
        assert!(zbus::block_on(show_item(&conn, Path::new("/c/a.mp4"))).is_err());
    }
}
