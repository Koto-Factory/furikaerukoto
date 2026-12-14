//! `furikaerukoto`: thin command-line client for the replay daemon. It talks
//! to the D-Bus interface `fyi.yoroi.Furikaerukoto1` (ADR 0001,
//! `docs/dbus.md`) and never captures or writes clips itself.

#![forbid(unsafe_code)]
#![warn(clippy::pedantic)]

use std::fmt;

/// Usage text, printed for `help` and after a usage error.
pub const USAGE: &str = "\
usage: furikaerukoto <command>

commands:
  save    save the buffer as a clip and print its path
  status  show recording state, buffer length and memory use
  start   start recording (starts the daemon if needed)
  stop    stop recording and free the buffer
  help    show this help
";

/// What the user asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// `save`
    Save,
    /// `status`
    Status,
    /// `start`
    Start,
    /// `stop`
    Stop,
    /// `help`, `-h`, `--help`
    Help,
}

/// The command line is not valid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UsageError {
    /// No command given.
    Missing,
    /// A command we don't know.
    Unknown(String),
    /// Arguments after the command.
    Unexpected(String),
}

impl fmt::Display for UsageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => f.write_str("no command given"),
            Self::Unknown(command) => write!(f, "unknown command '{command}'"),
            Self::Unexpected(arg) => write!(f, "unexpected argument '{arg}'"),
        }
    }
}

/// Parses the arguments after the program name.
///
/// # Errors
///
/// If no command, an unknown command or extra arguments are given.
pub fn parse<I, S>(args: I) -> Result<Command, UsageError>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let mut args = args.into_iter().map(Into::into);
    let command = match args.next().ok_or(UsageError::Missing)?.as_str() {
        "save" => Command::Save,
        "status" => Command::Status,
        "start" => Command::Start,
        "stop" => Command::Stop,
        "help" | "-h" | "--help" => Command::Help,
        other => return Err(UsageError::Unknown(other.to_owned())),
    };
    match args.next() {
        Some(extra) => Err(UsageError::Unexpected(extra)),
        None => Ok(command),
    }
}

/// The daemon's properties, as `status` shows them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Status {
    /// `State`
    pub state: String,
    /// `BufferedSeconds`
    pub buffered_seconds: f64,
    /// `BufferedBytes`
    pub buffered_bytes: u64,
    /// `LastError`
    pub last_error: String,
}

/// The text `status` prints.
#[must_use]
pub fn format_status(status: &Status) -> String {
    let mut text = format!(
        "state: {}\nbuffer: {:.1} s, {}\n",
        status.state,
        status.buffered_seconds,
        format_bytes(status.buffered_bytes)
    );
    if !status.last_error.is_empty() {
        text.push_str("error: ");
        text.push_str(&status.last_error);
        text.push('\n');
    }
    text
}

/// Bytes in binary units with one decimal (`412.3 MiB`); plain bytes below
/// 1 KiB.
#[must_use]
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["KiB", "MiB", "GiB", "TiB", "PiB", "EiB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    // Display only: the precision lost above 2^53 bytes doesn't show.
    #[allow(clippy::cast_precision_loss)]
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

/// Talking to the daemon.
pub mod client {
    use std::collections::HashMap;

    use zbus::fdo;
    use zbus::names::ErrorName;
    use zbus::proxy::MethodFlags;
    use zbus::{Connection, OwnedVariant, proxy};

    use crate::Status;

    /// Well-known bus name of the daemon.
    pub const BUS_NAME: &str = "fyi.yoroi.Furikaerukoto";
    /// Object path of the service.
    pub const OBJECT_PATH: &str = "/fyi/yoroi/Furikaerukoto";
    /// Interface name, major version included.
    pub const INTERFACE: &str = "fyi.yoroi.Furikaerukoto1";

    #[proxy(
        interface = "fyi.yoroi.Furikaerukoto1",
        default_service = "fyi.yoroi.Furikaerukoto",
        default_path = "/fyi/yoroi/Furikaerukoto"
    )]
    trait Furikaerukoto {
        fn save(&self) -> zbus::Result<String>;
        fn start(&self) -> zbus::Result<()>;
    }

    /// Calls `Save` and returns the clip's path.
    ///
    /// # Errors
    ///
    /// A message for the user: the daemon's reason, or why it could not be
    /// reached.
    pub async fn save(conn: &Connection) -> Result<String, String> {
        let proxy = FurikaerukotoProxy::builder(conn)
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .await
            .map_err(|e| describe(&e))?;
        proxy.save().await.map_err(|e| describe(&e))
    }

    /// Calls `Start` (ADR 0014). May start the daemon through D-Bus
    /// activation; a new daemon starts recording on its own.
    ///
    /// # Errors
    ///
    /// A message for the user.
    pub async fn start(conn: &Connection) -> Result<(), String> {
        let proxy = FurikaerukotoProxy::builder(conn)
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .await
            .map_err(|e| describe(&e))?;
        proxy.start().await.map_err(|e| describe(&e))
    }

    /// Calls `Stop` with `NO_AUTO_START`: a daemon is never started just to
    /// stop it. With no daemon nothing records, so that is a success.
    ///
    /// # Errors
    ///
    /// A message for the user.
    pub async fn stop(conn: &Connection) -> Result<(), String> {
        let proxy: zbus::Proxy<'_> = zbus::proxy::Builder::new(conn)
            .destination(BUS_NAME)
            .path(OBJECT_PATH)
            .interface(INTERFACE)
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .await
            .map_err(|e| describe(&e))?;
        match proxy
            .call_with_flags::<_, _, ()>("Stop", MethodFlags::NO_AUTO_START, &())
            .await
        {
            Ok(_) => Ok(()),
            Err(e) if is_not_running_error(&e) => Ok(()),
            Err(e) => Err(describe(&e)),
        }
    }

    fn is_not_running_error(e: &zbus::Error) -> bool {
        match e {
            zbus::Error::MethodError(name, _, _) => is_not_running(name),
            zbus::Error::FDO(e) => matches!(
                **e,
                fdo::Error::ServiceUnknown(_) | fdo::Error::NameHasNoOwner(_)
            ),
            _ => false,
        }
    }

    /// Reads all properties in one `GetAll`, so they come from one snapshot.
    /// Sent with `NO_AUTO_START`: starting the daemon starts recording and
    /// may show the portal dialog, so a status query must never do it
    /// (ADR 0006).
    ///
    /// # Errors
    ///
    /// A message for the user if the daemon could not be reached or sent
    /// something unexpected.
    pub async fn status(conn: &Connection) -> Result<Status, String> {
        let props: zbus::Proxy<'_> = zbus::proxy::Builder::new(conn)
            .destination(BUS_NAME)
            .path(OBJECT_PATH)
            .interface("org.freedesktop.DBus.Properties")
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .await
            .map_err(|e| describe(&e))?;
        let mut all: HashMap<String, OwnedVariant> = props
            .call_with_flags("GetAll", MethodFlags::NO_AUTO_START, &(INTERFACE,))
            .await
            .map_err(|e| describe(&e))?
            .ok_or_else(|| "the daemon sent no reply".to_owned())?;
        Ok(Status {
            state: take(&mut all, "State")?,
            buffered_seconds: take(&mut all, "BufferedSeconds")?,
            buffered_bytes: take(&mut all, "BufferedBytes")?,
            last_error: take(&mut all, "LastError")?,
        })
    }

    fn take<T>(all: &mut HashMap<String, OwnedVariant>, name: &str) -> Result<T, String>
    where
        T: TryFrom<OwnedVariant>,
    {
        let value = all
            .remove(name)
            .ok_or_else(|| format!("the daemon did not report {name}"))?;
        T::try_from(value)
            .map_err(|_| format!("the daemon reported {name} with an unexpected type"))
    }

    /// A message for the user. Errors from the daemon carry their own
    /// message; a missing daemon gets a clear one.
    #[must_use]
    pub fn describe(e: &zbus::Error) -> String {
        const NOT_RUNNING: &str =
            "the daemon is not running (fyi.yoroi.Furikaerukoto is not on the session bus)";
        match e {
            zbus::Error::MethodError(name, message, _) => {
                if is_not_running(name) {
                    NOT_RUNNING.to_owned()
                } else {
                    message.clone().unwrap_or_else(|| name.to_string())
                }
            }
            zbus::Error::FDO(e) => match **e {
                fdo::Error::ServiceUnknown(_) | fdo::Error::NameHasNoOwner(_) => {
                    NOT_RUNNING.to_owned()
                }
                ref e => e.to_string(),
            },
            e => e.to_string(),
        }
    }

    fn is_not_running(name: &ErrorName<'_>) -> bool {
        matches!(
            name.as_str(),
            "org.freedesktop.DBus.Error.ServiceUnknown"
                | "org.freedesktop.DBus.Error.NameHasNoOwner"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_commands() {
        assert_eq!(parse(["save"]), Ok(Command::Save));
        assert_eq!(parse(["status"]), Ok(Command::Status));
        assert_eq!(parse(["start"]), Ok(Command::Start));
        assert_eq!(parse(["stop"]), Ok(Command::Stop));
        for help in ["help", "-h", "--help"] {
            assert_eq!(parse([help]), Ok(Command::Help), "{help}");
        }
    }

    #[test]
    fn usage_lists_start_and_stop() {
        assert!(USAGE.contains("  start "), "{USAGE}");
        assert!(USAGE.contains("  stop "), "{USAGE}");
    }

    #[test]
    fn rejects_bad_command_lines() {
        assert_eq!(parse(Vec::<String>::new()), Err(UsageError::Missing));
        assert_eq!(parse(["bogus"]), Err(UsageError::Unknown("bogus".into())));
        assert_eq!(
            parse(["save", "now"]),
            Err(UsageError::Unexpected("now".into()))
        );
    }

    #[test]
    fn usage_errors_say_what_is_wrong() {
        assert_eq!(UsageError::Missing.to_string(), "no command given");
        assert_eq!(
            UsageError::Unknown("bogus".into()).to_string(),
            "unknown command 'bogus'"
        );
        assert_eq!(
            UsageError::Unexpected("now".into()).to_string(),
            "unexpected argument 'now'"
        );
    }

    #[test]
    fn formats_bytes_in_binary_units() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(1023), "1023 B");
        assert_eq!(format_bytes(1024), "1.0 KiB");
        assert_eq!(format_bytes(432_340_000), "412.3 MiB");
        assert_eq!(format_bytes(3 * 1024 * 1024 * 1024 / 2), "1.5 GiB");
        assert_eq!(format_bytes(u64::MAX), "16.0 EiB");
    }

    #[test]
    fn formats_a_recording_status() {
        let status = Status {
            state: "recording".into(),
            buffered_seconds: 30.04,
            buffered_bytes: 432_340_000,
            last_error: String::new(),
        };
        assert_eq!(
            format_status(&status),
            "state: recording\nbuffer: 30.0 s, 412.3 MiB\n"
        );
    }

    #[test]
    fn formats_an_error_status_with_its_reason() {
        let status = Status {
            state: "error".into(),
            buffered_seconds: 0.0,
            buffered_bytes: 0,
            last_error: "portal refused".into(),
        };
        assert_eq!(
            format_status(&status),
            "state: error\nbuffer: 0.0 s, 0 B\nerror: portal refused\n"
        );
    }
}
