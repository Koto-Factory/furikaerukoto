//! Reading the daemon's D-Bus messages (`docs/dbus.md`): property maps,
//! signals and errors turned into [`crate::model`] values.

use std::collections::HashMap;

use std::time::Duration;

use furikaerukoto_core::source::Source;
use zbus::message::{Flags, Type};
use zbus::names::ErrorName;
use zbus::{Message, OwnedVariant, fdo};

use crate::model::{PropertyUpdate, Status};

/// Well-known bus name of the daemon.
pub const BUS_NAME: &str = "fyi.yoroi.Furikaerukoto";
/// Object path of the service.
pub const OBJECT_PATH: &str = "/fyi/yoroi/Furikaerukoto";
/// Interface name, major version included.
pub const INTERFACE: &str = "fyi.yoroi.Furikaerukoto1";

/// How long `Save` may take before the window reports it as failed.
pub const SAVE_TIMEOUT: Duration = Duration::from_secs(60);

const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
/// The message bus itself.
pub const BUS: &str = "org.freedesktop.DBus";
/// The message bus's object path.
pub const BUS_PATH: &str = "/org/freedesktop/DBus";

/// A signal the window cares about.
#[derive(Debug, Clone, PartialEq)]
pub enum Incoming {
    /// `NameOwnerChanged` for the daemon's name: whether it now has an owner.
    OwnerChanged {
        /// The daemon is on the bus.
        running: bool,
    },
    /// `PropertiesChanged` for the daemon's interface.
    PropertiesChanged {
        /// The values it carried.
        update: PropertyUpdate,
        /// It invalidated properties without sending their values, so they
        /// must be read again.
        invalidated: bool,
    },
    /// `ClipSaved(path)`
    ClipSaved(String),
    /// `SaveFailed(reason)`
    SaveFailed(String),
    /// `SourceChangeFailed(reason)`
    SourceChangeFailed(String),
}

/// The status from a `GetAll` reply.
///
/// # Errors
///
/// A message for the user if a property is missing or has the wrong type.
pub fn status_from_all(mut all: HashMap<String, OwnedVariant>) -> Result<Status, String> {
    fn take<T: TryFrom<OwnedVariant>>(
        all: &mut HashMap<String, OwnedVariant>,
        name: &str,
    ) -> Result<T, String> {
        let value = all
            .remove(name)
            .ok_or_else(|| format!("the daemon did not report {name}"))?;
        T::try_from(value)
            .map_err(|_| format!("the daemon reported {name} with an unexpected type"))
    }
    Ok(Status {
        state: take(&mut all, "State")?,
        buffered_seconds: take(&mut all, "BufferedSeconds")?,
        buffered_bytes: take(&mut all, "BufferedBytes")?,
        last_error: take(&mut all, "LastError")?,
        // An older daemon that still runs after an update has none.
        wake_phrase: take(&mut all, "WakePhrase").unwrap_or_else(|_| "off".into()),
        wake_phrase_model: take(&mut all, "WakePhraseModel").unwrap_or_default(),
        source: take(&mut all, "Source").map_or(None, source_from_dict),
    })
}

/// The value of `Source`; `None` for the empty one, when nothing is
/// recorded. Unknown entries and values of the wrong type are skipped.
fn source_from_dict(mut dict: HashMap<String, OwnedVariant>) -> Option<Source> {
    fn take<T: TryFrom<OwnedVariant>>(
        dict: &mut HashMap<String, OwnedVariant>,
        key: &str,
    ) -> Option<T> {
        T::try_from(dict.remove(key)?).ok()
    }
    if dict.is_empty() {
        return None;
    }
    Some(Source {
        position: take(&mut dict, "position"),
        size: take(&mut dict, "size"),
        mapping_id: take(&mut dict, "mapping_id"),
    })
}

/// The values a `PropertiesChanged` signal carried. Unknown properties and
/// values of the wrong type are skipped.
#[must_use]
pub fn update_from_changed(changed: HashMap<String, OwnedVariant>) -> PropertyUpdate {
    let mut update = PropertyUpdate::default();
    for (name, value) in changed {
        match name.as_str() {
            "State" => update.state = value.try_into().ok(),
            "BufferedSeconds" => update.buffered_seconds = value.try_into().ok(),
            "BufferedBytes" => update.buffered_bytes = value.try_into().ok(),
            "LastError" => update.last_error = value.try_into().ok(),
            "WakePhrase" => update.wake_phrase = value.try_into().ok(),
            "WakePhraseModel" => update.wake_phrase_model = value.try_into().ok(),
            "Source" => update.source = value.try_into().ok().map(source_from_dict),
            _ => {}
        }
    }
    update
}

/// The `GetAll` call for the daemon's properties, with `NO_AUTO_START` so a
/// read never starts the daemon (ADR 0006).
///
/// # Errors
///
/// Never in practice: the names are constants.
pub fn get_all_call() -> zbus::Result<Message> {
    Message::method_call(OBJECT_PATH, "GetAll")
        .destination(BUS_NAME)
        .interface(PROPERTIES)
        .with_flags(Flags::NO_AUTO_START)
        .build(&(INTERFACE,))
}

/// What a message means to the window; `None` for everything else.
///
/// Signals with a destination are ignored: any client can send a signal
/// straight to the window, past its match rules. The daemon's signals and
/// `NameOwnerChanged` are broadcast, and the bus delivers broadcasts only
/// through the window's match rules, which name the sender.
#[must_use]
pub fn classify(message: &Message) -> Option<Incoming> {
    let header = message.header();
    if message.message_type() != Type::Signal || header.destination().is_some() {
        return None;
    }
    let path = header.path()?.as_str();
    let interface = header.interface()?.as_str();
    let member = header.member()?.as_str();
    let body = message.body();
    match (path, interface, member) {
        (BUS_PATH, BUS, "NameOwnerChanged") => {
            let (name, _old, new): (String, String, String) = body.deserialize().ok()?;
            (name == BUS_NAME).then_some(Incoming::OwnerChanged {
                running: !new.is_empty(),
            })
        }
        (OBJECT_PATH, PROPERTIES, "PropertiesChanged") => {
            let (iface, changed, invalidated): (
                String,
                HashMap<String, OwnedVariant>,
                Vec<String>,
            ) = body.deserialize().ok()?;
            (iface == INTERFACE).then(|| Incoming::PropertiesChanged {
                update: update_from_changed(changed),
                invalidated: !invalidated.is_empty(),
            })
        }
        (OBJECT_PATH, INTERFACE, "ClipSaved") => {
            let (path,): (String,) = body.deserialize().ok()?;
            Some(Incoming::ClipSaved(path))
        }
        (OBJECT_PATH, INTERFACE, "SaveFailed") => {
            let (reason,): (String,) = body.deserialize().ok()?;
            Some(Incoming::SaveFailed(reason))
        }
        (OBJECT_PATH, INTERFACE, "SourceChangeFailed") => {
            let (reason,): (String,) = body.deserialize().ok()?;
            Some(Incoming::SourceChangeFailed(reason))
        }
        _ => None,
    }
}

/// The error says nobody owns the daemon's name.
#[must_use]
pub fn is_not_running(e: &zbus::Error) -> bool {
    match e {
        zbus::Error::MethodError(name, _, _) => is_not_running_name(name),
        zbus::Error::FDO(e) => matches!(
            **e,
            fdo::Error::ServiceUnknown(_) | fdo::Error::NameHasNoOwner(_)
        ),
        _ => false,
    }
}

fn is_not_running_name(name: &ErrorName<'_>) -> bool {
    matches!(
        name.as_str(),
        "org.freedesktop.DBus.Error.ServiceUnknown" | "org.freedesktop.DBus.Error.NameHasNoOwner"
    )
}

/// A message for the user when reading the daemon failed.
#[must_use]
pub fn describe(e: &zbus::Error) -> String {
    if is_not_running(e) {
        return "the daemon is not running".to_owned();
    }
    own_message(e)
}

/// A message for the user when `Save` failed. `Save` may start the daemon, so
/// "not running" here means it could not be started.
#[must_use]
pub fn describe_save_error(e: &zbus::Error) -> String {
    if is_not_running(e) {
        return "the daemon is not running and could not be started".to_owned();
    }
    if matches!(e, zbus::Error::InputOutput(io) if io.kind() == std::io::ErrorKind::TimedOut) {
        return format!(
            "the daemon did not answer within {} s",
            SAVE_TIMEOUT.as_secs()
        );
    }
    own_message(e)
}

/// Errors from the daemon carry their own message; everything else is shown
/// as zbus words it.
fn own_message(e: &zbus::Error) -> String {
    match e {
        zbus::Error::MethodError(name, message, _) => {
            message.clone().unwrap_or_else(|| name.to_string())
        }
        e => e.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::Variant;
    use zbus::names::OwnedErrorName;

    fn value<'a>(v: impl Into<Variant<'a>>) -> OwnedVariant {
        OwnedVariant::try_from(v.into()).unwrap()
    }

    fn all_properties() -> HashMap<String, OwnedVariant> {
        HashMap::from([
            ("State".to_owned(), value("recording")),
            ("BufferedSeconds".to_owned(), value(30.5_f64)),
            ("BufferedBytes".to_owned(), value(1024_u64)),
            ("LastError".to_owned(), value("")),
            ("WakePhrase".to_owned(), value("listening")),
            ("WakePhraseModel".to_owned(), value("hey_jarvis-2.2.0")),
        ])
    }

    fn signal<B>(path: &str, interface: &str, member: &str, body: &B) -> Message
    where
        B: zbus::export::serde::Serialize + zbus::DynamicType,
    {
        Message::signal(path, interface, member)
            .build(body)
            .unwrap()
    }

    fn method_error(name: &str, message: Option<&str>) -> zbus::Error {
        let call = Message::method_call(OBJECT_PATH, "Save")
            .build(&())
            .unwrap();
        zbus::Error::MethodError(
            OwnedErrorName::try_from(name).unwrap(),
            message.map(str::to_owned),
            call,
        )
    }

    fn source_value() -> OwnedVariant {
        value(HashMap::from([
            ("type", Variant::from("monitor")),
            ("position", Variant::from((1920, 0))),
            ("size", Variant::from((1920, 1080))),
            ("mapping_id", Variant::from("DP-2")),
            ("something_new", Variant::from(true)),
        ]))
    }

    fn source() -> Source {
        Source {
            position: Some((1920, 0)),
            size: Some((1920, 1080)),
            mapping_id: Some("DP-2".into()),
        }
    }

    #[test]
    fn reads_the_source() {
        let mut all = all_properties();
        all.insert("Source".into(), source_value());
        assert_eq!(status_from_all(all).unwrap().source, Some(source()));

        let changed = |v| update_from_changed(HashMap::from([("Source".to_owned(), v)])).source;
        assert_eq!(changed(source_value()), Some(Some(source())));
        // Nothing is recorded any more.
        let empty = HashMap::<&str, Variant<'_>>::new();
        assert_eq!(changed(value(empty)), Some(None));
        // The portal said nothing, but something is recorded.
        let bare = HashMap::from([("type", Variant::from("monitor"))]);
        assert_eq!(changed(value(bare)), Some(Some(Source::default())));
    }

    #[test]
    fn reads_a_failed_source_change() {
        let message = signal(
            OBJECT_PATH,
            INTERFACE,
            "SourceChangeFailed",
            &("no portal",),
        );
        assert_eq!(
            classify(&message),
            Some(Incoming::SourceChangeFailed("no portal".into()))
        );
    }

    #[test]
    fn reads_a_get_all_reply() {
        assert_eq!(
            status_from_all(all_properties()),
            Ok(Status {
                state: "recording".into(),
                buffered_seconds: 30.5,
                buffered_bytes: 1024,
                last_error: String::new(),
                wake_phrase: "listening".into(),
                wake_phrase_model: "hey_jarvis-2.2.0".into(),
                source: None,
            })
        );
    }

    /// After an update the old daemon may still run.
    #[test]
    fn a_daemon_without_the_wake_phrase_is_fine() {
        let mut all = all_properties();
        all.remove("WakePhrase");
        all.remove("WakePhraseModel");
        let status = status_from_all(all).unwrap();
        assert_eq!(status.wake_phrase, "off");
        assert_eq!(status.wake_phrase_model, "");
    }

    #[test]
    fn a_get_all_reply_must_be_complete_and_well_typed() {
        let mut missing = all_properties();
        missing.remove("BufferedBytes");
        assert_eq!(
            status_from_all(missing),
            Err("the daemon did not report BufferedBytes".into())
        );

        let mut wrong = all_properties();
        wrong.insert("State".into(), value(3_u32));
        assert_eq!(
            status_from_all(wrong),
            Err("the daemon reported State with an unexpected type".into())
        );
    }

    #[test]
    fn reads_changed_properties_and_skips_the_rest() {
        let changed = HashMap::from([
            ("BufferedSeconds".to_owned(), value(12.0_f64)),
            ("BufferedBytes".to_owned(), value("not a number")),
            ("WakePhrase".to_owned(), value("bluetooth")),
            ("WakePhraseModel".to_owned(), value("")),
            ("Unknown".to_owned(), value(1_u8)),
        ]);
        assert_eq!(
            update_from_changed(changed),
            PropertyUpdate {
                buffered_seconds: Some(12.0),
                wake_phrase: Some("bluetooth".into()),
                wake_phrase_model: Some(String::new()),
                ..PropertyUpdate::default()
            }
        );
    }

    #[test]
    fn classifies_properties_changed() {
        let changed = HashMap::from([("State".to_owned(), value("error"))]);
        let msg = signal(
            OBJECT_PATH,
            PROPERTIES,
            "PropertiesChanged",
            &(INTERFACE, changed, Vec::<String>::new()),
        );
        assert_eq!(
            classify(&msg),
            Some(Incoming::PropertiesChanged {
                update: PropertyUpdate {
                    state: Some("error".into()),
                    ..PropertyUpdate::default()
                },
                invalidated: false,
            })
        );

        let msg = signal(
            OBJECT_PATH,
            PROPERTIES,
            "PropertiesChanged",
            &(
                INTERFACE,
                HashMap::<String, OwnedVariant>::new(),
                vec!["State".to_owned()],
            ),
        );
        assert_eq!(
            classify(&msg),
            Some(Incoming::PropertiesChanged {
                update: PropertyUpdate::default(),
                invalidated: true,
            })
        );
    }

    #[test]
    fn ignores_properties_of_other_interfaces_and_objects() {
        let changed = HashMap::from([("State".to_owned(), value("error"))]);
        let body = ("org.example.Other", changed, Vec::<String>::new());
        let msg = signal(OBJECT_PATH, PROPERTIES, "PropertiesChanged", &body);
        assert_eq!(classify(&msg), None);

        let changed = HashMap::from([("State".to_owned(), value("error"))]);
        let body = (INTERFACE, changed, Vec::<String>::new());
        let msg = signal("/elsewhere", PROPERTIES, "PropertiesChanged", &body);
        assert_eq!(classify(&msg), None);
    }

    #[test]
    fn classifies_save_signals() {
        let msg = signal(OBJECT_PATH, INTERFACE, "ClipSaved", &("/clips/a.mp4",));
        assert_eq!(
            classify(&msg),
            Some(Incoming::ClipSaved("/clips/a.mp4".into()))
        );
        let msg = signal(OBJECT_PATH, INTERFACE, "SaveFailed", &("disk full",));
        assert_eq!(
            classify(&msg),
            Some(Incoming::SaveFailed("disk full".into()))
        );
        let msg = signal(OBJECT_PATH, INTERFACE, "Other", &("x",));
        assert_eq!(classify(&msg), None);
    }

    #[test]
    fn classifies_owner_changes_of_the_daemon_only() {
        let appeared = signal(BUS_PATH, BUS, "NameOwnerChanged", &(BUS_NAME, "", ":1.42"));
        assert_eq!(
            classify(&appeared),
            Some(Incoming::OwnerChanged { running: true })
        );
        let left = signal(BUS_PATH, BUS, "NameOwnerChanged", &(BUS_NAME, ":1.42", ""));
        assert_eq!(
            classify(&left),
            Some(Incoming::OwnerChanged { running: false })
        );
        let other = signal(
            BUS_PATH,
            BUS,
            "NameOwnerChanged",
            &("org.example.Other", "", ":1.7"),
        );
        assert_eq!(classify(&other), None);
    }

    #[test]
    fn ignores_method_calls_and_malformed_signals() {
        let call = Message::method_call(OBJECT_PATH, "ClipSaved")
            .interface(INTERFACE)
            .build(&("/clips/a.mp4",))
            .unwrap();
        assert_eq!(classify(&call), None);

        let msg = signal(OBJECT_PATH, INTERFACE, "ClipSaved", &(7_u32,));
        assert_eq!(classify(&msg), None);
    }

    #[test]
    fn ignores_signals_sent_straight_to_the_window() {
        let directed = Message::signal(OBJECT_PATH, INTERFACE, "ClipSaved")
            .destination(":1.5")
            .build(&("/clips/fake.mp4",))
            .unwrap();
        assert_eq!(classify(&directed), None);

        let directed = Message::signal(BUS_PATH, BUS, "NameOwnerChanged")
            .destination(":1.5")
            .build(&(BUS_NAME, ":1.42", ""))
            .unwrap();
        assert_eq!(classify(&directed), None);
    }

    #[test]
    fn get_all_never_starts_the_daemon() {
        let call = get_all_call().unwrap();
        let header = call.header();
        assert!(
            header
                .primary()
                .flags()
                .contains(zbus::message::Flags::NO_AUTO_START)
        );
        assert_eq!(header.destination().unwrap().as_str(), BUS_NAME);
        assert_eq!(header.path().unwrap().as_str(), OBJECT_PATH);
        assert_eq!(header.interface().unwrap().as_str(), PROPERTIES);
        assert_eq!(header.member().unwrap().as_str(), "GetAll");
        let (interface,): (String,) = call.body().deserialize().unwrap();
        assert_eq!(interface, INTERFACE);
    }

    #[test]
    fn a_save_that_times_out_says_so() {
        let e = zbus::Error::from(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "timed out",
        ));
        assert_eq!(
            describe_save_error(&e),
            "the daemon did not answer within 60 s"
        );
    }

    #[test]
    fn recognises_a_missing_daemon() {
        let unknown = zbus::Error::FDO(Box::new(fdo::Error::ServiceUnknown("x".into())));
        let no_owner = zbus::Error::FDO(Box::new(fdo::Error::NameHasNoOwner("x".into())));
        let raw = method_error("org.freedesktop.DBus.Error.ServiceUnknown", None);
        for e in [&unknown, &no_owner, &raw] {
            assert!(is_not_running(e), "{e}");
            assert_eq!(describe(e), "the daemon is not running");
            assert_eq!(
                describe_save_error(e),
                "the daemon is not running and could not be started"
            );
        }
        let other = method_error("fyi.yoroi.Furikaerukoto1.Error.SaveFailed", Some("x"));
        assert!(!is_not_running(&other));
    }

    #[test]
    fn daemon_errors_carry_their_own_message() {
        let e = method_error(
            "fyi.yoroi.Furikaerukoto1.Error.NotRecording",
            Some("recording is not running"),
        );
        assert_eq!(describe_save_error(&e), "recording is not running");
        assert_eq!(describe(&e), "recording is not running");

        let e = method_error("fyi.yoroi.Furikaerukoto1.Error.SaveFailed", None);
        assert_eq!(
            describe_save_error(&e),
            "fyi.yoroi.Furikaerukoto1.Error.SaveFailed"
        );
    }
}
