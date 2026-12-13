//! Desktop notifications (#19) against a fake notification server on a
//! private bus.

mod support;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use furikaerukoto_daemon::notify::{Notice, send};
use support::{PrivateBus, run};
use zbus::OwnedVariant;
use zbus::connection::Builder;
use zbus::interface;

type Call = (
    String,
    String,
    String,
    String,
    HashMap<String, OwnedVariant>,
    i32,
);

#[derive(Default, Clone)]
struct FakeServer {
    calls: Arc<Mutex<Vec<Call>>>,
}

#[interface(name = "org.freedesktop.Notifications")]
impl FakeServer {
    #[allow(clippy::too_many_arguments)]
    fn notify(
        &self,
        app_name: String,
        _replaces_id: u32,
        app_icon: String,
        summary: String,
        body: String,
        _actions: Vec<String>,
        hints: HashMap<String, OwnedVariant>,
        expire_timeout: i32,
    ) -> u32 {
        let mut calls = self.calls.lock().unwrap();
        calls.push((app_name, app_icon, summary, body, hints, expire_timeout));
        u32::try_from(calls.len()).unwrap()
    }
}

#[test]
fn sends_a_notification_for_a_saved_clip() {
    run(|| async {
        let bus = PrivateBus::require();
        let server = FakeServer::default();
        let _srv = Builder::address(bus.address())
            .name("org.freedesktop.Notifications")
            .serve_at("/org/freedesktop/Notifications", server.clone())
            .build()
            .await
            .unwrap();
        let client = bus.connect().await;

        send(&client, &Notice::Saved("/clips/Clip_1.mp4".into()))
            .await
            .unwrap();

        let calls = server.calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        let (app, _icon, summary, body, hints, _timeout) = &calls[0];
        assert_eq!(app, "furikaerukoto");
        assert_eq!(summary, "Clip saved");
        assert_eq!(body, "/clips/Clip_1.mp4");
        let entry: String = hints["desktop-entry"]
            .try_clone()
            .unwrap()
            .try_into()
            .unwrap();
        assert_eq!(entry, "fyi.yoroi.Furikaerukoto");
    });
}

#[test]
fn without_a_server_sending_fails_quickly() {
    run(|| async {
        let bus = PrivateBus::require();
        let client = bus.connect().await;
        assert!(
            send(&client, &Notice::SaveFailed("x".into()))
                .await
                .is_err()
        );
    });
}
