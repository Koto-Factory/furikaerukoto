//! `Settings` in the QML module: what `config.toml` says, and changing it
//! one key at a time (#96, ADR 0019). The file is the only state: every
//! change is written first and shown once read back.

// cxx-qt generates `unsafe` FFI glue; see `bridge.rs`. No hand-written
// unsafe code here.
#![allow(unsafe_code)]
// The generated constructor boxes the (small) Rust struct.
#![allow(clippy::unnecessary_box_returns)]

use std::path::{Path, PathBuf};
use std::pin::Pin;

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QList, QString, QVariant};

use furikaerukoto_core::config::{Config, MEMORY_CAP_MB};
use furikaerukoto_core::config_edit::Setting;
use furikaerukoto_core::locations::{config_path, load, resolve_clip_dir};

use crate::app_bus::{start_recording, stop_recording};
use crate::config_file;
use crate::model::StateKind;
use crate::now_bridge::{map, text};
use crate::restart::{Offer, Restart};
use crate::scan::watch_target;
use crate::settings_view::{Choice, memory_note, offer_view, video_view};

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qvariant.h");
        type QVariant = cxx_qt_lib::QVariant;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qproperty(i32, seconds, READ, NOTIFY)]
        #[qproperty(i32, memory_cap, READ, NOTIFY)]
        #[qproperty(i32, automatic_cap, READ, NOTIFY)]
        #[qproperty(QString, memory_note, READ, NOTIFY)]
        #[qproperty(QString, encoder, READ, NOTIFY)]
        #[qproperty(QString, codec, READ, NOTIFY)]
        #[qproperty(QVariant, codecs, READ, NOTIFY)]
        #[qproperty(QString, codec_note, READ, NOTIFY)]
        #[qproperty(QString, resolution, READ, NOTIFY)]
        #[qproperty(QVariant, resolutions, READ, NOTIFY)]
        #[qproperty(QString, resolution_note, READ, NOTIFY)]
        #[qproperty(i32, framerate, READ, NOTIFY)]
        #[qproperty(i32, bitrate, READ, NOTIFY)]
        #[qproperty(bool, system_audio, READ, NOTIFY)]
        #[qproperty(bool, microphone, READ, NOTIFY)]
        #[qproperty(bool, bluetooth_microphone, READ, NOTIFY)]
        #[qproperty(QString, clip_dir, READ, NOTIFY)]
        #[qproperty(bool, default_clip_dir, READ, NOTIFY)]
        #[qproperty(bool, notifications, READ, NOTIFY)]
        #[qproperty(bool, popup, READ, NOTIFY)]
        #[qproperty(bool, wake_phrase, READ, NOTIFY)]
        #[qproperty(QString, wake_phrase_model, READ, NOTIFY)]
        #[qproperty(QString, color_scheme, READ, NOTIFY)]
        #[qproperty(bool, background_pattern, READ, NOTIFY)]
        #[qproperty(QString, file_error, READ, NOTIFY)]
        #[qproperty(QString, failed_key, READ, NOTIFY)]
        #[qproperty(QString, failure, READ, NOTIFY)]
        #[qproperty(bool, offered, READ, NOTIFY)]
        #[qproperty(QString, offer_text, READ, NOTIFY)]
        #[qproperty(QString, offer_note, READ, NOTIFY)]
        #[qproperty(QString, offer_action, READ, NOTIFY)]
        #[qproperty(bool, restarting, READ, NOTIFY)]
        #[qproperty(bool, restart_failed, READ, NOTIFY)]
        type Settings = super::SettingsRust;

        /// Reads the file and follows it from now on; also called on every
        /// change of the file or its folder.
        #[qinvokable]
        fn refresh(self: Pin<&mut Settings>);

        /// Writes `key` (`table.key`). A failure goes to `failedKey` and
        /// `failure`.
        #[qinvokable]
        fn set_number(self: Pin<&mut Settings>, key: &QString, value: i32);
        #[qinvokable]
        fn set_switch(self: Pin<&mut Settings>, key: &QString, on: bool);
        #[qinvokable]
        fn set_text(self: Pin<&mut Settings>, key: &QString, value: &QString);
        /// Removes `key`, so its default applies.
        #[qinvokable]
        fn unset(self: Pin<&mut Settings>, key: &QString);

        /// The daemon's state (`DaemonStatus.stateKind`).
        #[qinvokable]
        fn daemon_state(self: Pin<&mut Settings>, state: &QString);
        /// Does what is offered: restarts or starts recording.
        #[qinvokable]
        fn restart(self: Pin<&mut Settings>);
    }

    unsafe extern "C++" {
        include!("furikaerukoto-ui/cpp/config_watcher.h");
        /// Watches `dir` and `file` (empty: not) and calls `refresh` on the
        /// Qt thread on every change.
        fn watch_settings(settings: Pin<&mut Settings>, dir: &QString, file: &QString);
    }

    impl cxx_qt::Threading for Settings {}
}

/// Backing data of [`qobject::Settings`].
#[derive(Default)]
#[allow(clippy::struct_excessive_bools)] // one per switch
pub struct SettingsRust {
    seconds: i32,
    /// In MB; 0: automatic.
    memory_cap: i32,
    /// What automatic comes to, in MB.
    automatic_cap: i32,
    memory_note: QString,
    encoder: QString,
    /// The one in use; software ignores what the file says (ADR 0023).
    codec: QString,
    /// Pills to choose from, see [`choices`].
    codecs: QVariant,
    codec_note: QString,
    resolution: QString,
    resolutions: QVariant,
    resolution_note: QString,
    framerate: i32,
    /// In kbit/s.
    bitrate: i32,
    system_audio: bool,
    microphone: bool,
    bluetooth_microphone: bool,
    /// Where clips go, also when it is the default.
    clip_dir: QString,
    default_clip_dir: bool,
    notifications: bool,
    popup: bool,
    wake_phrase: bool,
    /// ID of the chosen phrase (ADR 0025).
    wake_phrase_model: QString,
    /// ID of the colour scheme (ADR 0028).
    color_scheme: QString,
    /// Whether the window shows the scheme's pattern (ADR 0031).
    background_pattern: bool,
    /// Why the file cannot be used; empty otherwise.
    file_error: QString,
    /// The key the last change failed for, and why; empty otherwise.
    failed_key: QString,
    failure: QString,
    /// The banner is shown: there is something to apply, or it is being
    /// applied.
    offered: bool,
    offer_text: QString,
    offer_note: QString,
    offer_action: QString,
    restarting: bool,
    restart_failed: bool,
    /// Why the last restart failed; empty otherwise.
    restart_error: String,
    /// The last valid config read.
    config: Config,
    restart: Restart,
}

macro_rules! set {
    ($obj:ident, $field:ident, $changed:ident, $value:expr) => {{
        let value = $value;
        if $obj.rust().$field != value {
            $obj.as_mut().rust_mut().$field = value;
            $obj.as_mut().$changed();
        }
    }};
}

/// `options` of a `ChoicePills`.
pub(crate) fn choices(all: &[Choice]) -> QVariant {
    let mut list = QList::<QVariant>::default();
    for choice in all {
        list.append(map(&[
            ("text", text(&choice.text)),
            ("value", text(&choice.value)),
        ]));
    }
    QVariant::from(&list)
}

/// Every number in the config fits.
fn int(n: u32) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

/// The automatic memory limit in whole MB, rounded up and within what an
/// explicit one may be.
fn automatic_cap(config: &Config) -> u32 {
    let mut config = config.clone();
    config.buffer.memory_cap_mb = None;
    let mb = config.replay_config().memory_cap.div_ceil(1_000_000);
    u32::try_from(mb)
        .unwrap_or(u32::MAX)
        .clamp(*MEMORY_CAP_MB.start(), *MEMORY_CAP_MB.end())
}

fn file() -> Option<PathBuf> {
    config_path(
        std::env::var_os("XDG_CONFIG_HOME"),
        std::env::var_os("HOME"),
    )
}

const NO_HOME: &str = "cannot find the config folder: HOME is not set";

impl qobject::Settings {
    fn refresh(mut self: Pin<&mut Self>) {
        let Some(path) = file() else {
            set!(self, file_error, file_error_changed, QString::from(NO_HOME));
            return;
        };
        // Aimed before reading, so a change right after the read is seen.
        let as_qstring = |p: Option<&Path>| QString::from(p.and_then(Path::to_str).unwrap_or(""));
        let dir = path.parent().and_then(watch_target);
        let watched = Some(path.as_path()).filter(|p| p.is_file());
        qobject::watch_settings(
            self.as_mut(),
            &as_qstring(dir.as_deref()),
            &as_qstring(watched),
        );
        match load(&path) {
            Ok(config) => {
                self.as_mut().show(&config);
                self.as_mut().rust_mut().config = config;
                set!(self, file_error, file_error_changed, QString::default());
            }
            Err(e) => {
                set!(
                    self,
                    file_error,
                    file_error_changed,
                    QString::from(&e.to_string())
                );
            }
        }
        self.show_offer();
    }

    fn show(mut self: Pin<&mut Self>, c: &Config) {
        set!(self, seconds, seconds_changed, int(c.buffer.seconds));
        let cap = c.buffer.memory_cap_mb.map_or(0, int);
        set!(self, memory_cap, memory_cap_changed, cap);
        let automatic = automatic_cap(c);
        set!(self, automatic_cap, automatic_cap_changed, int(automatic));
        let note = QString::from(&memory_note(c.buffer.memory_cap_mb, automatic));
        set!(self, memory_note, memory_note_changed, note);
        let video = video_view(&c.video);
        let encoder = QString::from(&c.video.encoder.to_string());
        set!(self, encoder, encoder_changed, encoder);
        set!(self, codecs, codecs_changed, choices(&video.codecs));
        let codec = QString::from(&video.codec.to_string());
        set!(self, codec, codec_changed, codec);
        let note = QString::from(video.codec_note);
        set!(self, codec_note, codec_note_changed, note);
        let resolutions = choices(&video.resolutions);
        set!(self, resolutions, resolutions_changed, resolutions);
        let resolution = QString::from(&c.video.resolution.to_string());
        set!(self, resolution, resolution_changed, resolution);
        let note = QString::from(video.resolution_note);
        set!(self, resolution_note, resolution_note_changed, note);
        set!(self, framerate, framerate_changed, int(c.video.framerate));
        set!(self, bitrate, bitrate_changed, int(c.video.bitrate_kbps));
        set!(self, system_audio, system_audio_changed, c.audio.system);
        set!(self, microphone, microphone_changed, c.audio.microphone);
        let on = c.audio.bluetooth_microphone;
        set!(self, bluetooth_microphone, bluetooth_microphone_changed, on);
        let default = c.clips.directory.is_none();
        set!(self, default_clip_dir, default_clip_dir_changed, default);
        let dir = resolve_clip_dir(c.clips.directory.as_deref()).map_or_else(
            |_| QString::default(),
            |dir| QString::from(dir.to_string_lossy().as_ref()),
        );
        set!(self, clip_dir, clip_dir_changed, dir);
        let on = c.notifications.enabled;
        set!(self, notifications, notifications_changed, on);
        set!(self, popup, popup_changed, c.popup.enabled);
        let on = c.wake_phrase.enabled;
        set!(self, wake_phrase, wake_phrase_changed, on);
        let id = QString::from(c.wake_phrase.model.id());
        set!(self, wake_phrase_model, wake_phrase_model_changed, id);
        let id = QString::from(c.appearance.color_scheme.id());
        set!(self, color_scheme, color_scheme_changed, id);
        let on = c.appearance.background_pattern;
        set!(self, background_pattern, background_pattern_changed, on);
    }

    fn set_number(self: Pin<&mut Self>, key: &QString, value: i32) {
        // The controls take digits only; core has the range.
        let value = Setting::Integer(u32::try_from(value).unwrap_or(0));
        self.change(key, Some(&value));
    }

    fn set_switch(self: Pin<&mut Self>, key: &QString, on: bool) {
        self.change(key, Some(&Setting::Boolean(on)));
    }

    fn set_text(self: Pin<&mut Self>, key: &QString, value: &QString) {
        self.change(key, Some(&Setting::Text(value.to_string())));
    }

    fn unset(self: Pin<&mut Self>, key: &QString) {
        self.change(key, None);
    }

    fn change(mut self: Pin<&mut Self>, key: &QString, value: Option<&Setting>) {
        // Another program may have changed the file since the last read.
        self.as_mut().refresh();
        let old = self.rust().config.clone();
        let name = key.to_string();
        let result = match (file(), name.split_once('.')) {
            (Some(path), Some((table, key))) => config_file::change(&path, table, key, value),
            (None, _) => Err(NO_HOME.to_owned()),
            (_, None) => Err(format!("unknown setting {name}")),
        };
        let (failed_key, failure) = match result {
            Ok(()) => {
                self.as_mut().rust_mut().restart.changed(old);
                (QString::default(), QString::default())
            }
            Err(e) => {
                eprintln!("furikaerukoto-ui: settings: {name}: {e}");
                (key.clone(), QString::from(&e))
            }
        };
        set!(self, failure, failure_changed, failure);
        set!(self, failed_key, failed_key_changed, failed_key);
        self.refresh();
    }

    fn daemon_state(mut self: Pin<&mut Self>, state: &QString) {
        let state = StateKind::from_name(&state.to_string()).unwrap_or(StateKind::Unknown);
        self.as_mut().rust_mut().restart.state(state);
        self.show_offer();
    }

    fn show_offer(mut self: Pin<&mut Self>) {
        let rust = self.rust();
        let offer = rust.restart.offer(&rust.config);
        let view = offer_view(offer, &rust.restart_error);
        let failed = !rust.restart_error.is_empty();
        let offered = offer != Offer::None || rust.restarting;
        let text = QString::from(&view.text);
        set!(self, offer_text, offer_text_changed, text);
        let note = QString::from(view.note);
        set!(self, offer_note, offer_note_changed, note);
        let action = QString::from(view.action);
        set!(self, offer_action, offer_action_changed, action);
        set!(self, restart_failed, restart_failed_changed, failed);
        set!(self, offered, offered_changed, offered);
    }

    fn restart(mut self: Pin<&mut Self>) {
        let offer = self.rust().restart.offer(&self.rust().config);
        if self.rust().restarting || offer == Offer::None {
            return;
        }
        self.as_mut().rust_mut().restart_error.clear();
        set!(self, restarting, restarting_changed, true);
        self.as_mut().show_offer();
        let thread = self.qt_thread();
        std::thread::spawn(move || {
            let result = zbus::block_on(async {
                let conn = zbus::Connection::session().await?;
                if offer == Offer::Restart {
                    stop_recording(&conn).await?;
                }
                start_recording(&conn).await
            });
            // Fails only if the window is gone.
            let _ = thread.queue(move |settings| settings.restarted(result));
        });
    }

    fn restarted(mut self: Pin<&mut Self>, result: zbus::Result<()>) {
        set!(self, restarting, restarting_changed, false);
        match result {
            Ok(()) => self.as_mut().rust_mut().restart.applied(),
            Err(e) => {
                let e = format!("Cannot restart recording: {e}");
                eprintln!("furikaerukoto-ui: settings: {e}");
                self.as_mut().rust_mut().restart_error = e;
            }
        }
        self.show_offer();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_automatic_cap_ignores_an_explicit_one_and_stays_in_range() {
        let mut config = Config::default();
        config.buffer.memory_cap_mb = Some(20);
        assert_eq!(automatic_cap(&config), 49);
        config.buffer.seconds = 5;
        config.video.bitrate_kbps = 1000;
        assert_eq!(automatic_cap(&config), 16);
    }
}
