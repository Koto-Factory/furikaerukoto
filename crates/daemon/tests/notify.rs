//! Desktop notifications (#19) against a fake notification server on a
//! private bus.

mod support;

use furikaerukoto_daemon::notify::{Notice, send};
use support::{FakeNotifications, PrivateBus, run};

#[test]
fn sends_a_notification_for_a_saved_clip() {
    run(|| async {
        let bus = PrivateBus::require();
        let server = FakeNotifications::serve(&bus).await;
        let client = bus.connect().await;

        send(&client, &Notice::Saved("/clips/Clip_1.mp4".into()))
            .await
            .unwrap();

        let calls = server.calls();
        assert_eq!(calls.len(), 1);
        let (app, icon, summary, body, hints, _timeout) = &calls[0];
        assert_eq!(app, "furikaerukoto");
        assert_eq!(icon, "fyi.yoroi.Furikaerukoto");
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
