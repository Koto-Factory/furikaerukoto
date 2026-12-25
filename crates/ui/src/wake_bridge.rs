//! `WakeModel` in the QML module: the wake phrase's detection model on this
//! computer, and downloading or removing it when the user asks (#110,
//! ADR 0024). The only place in furikaerukoto that uses the network.

// cxx-qt generates `unsafe` FFI glue; see `bridge.rs`. No hand-written
// unsafe code here.
#![allow(unsafe_code)]
// The generated constructor boxes the (small) Rust struct.
#![allow(clippy::unnecessary_box_returns)]

use std::path::PathBuf;
use std::pin::Pin;

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QByteArray, QString};

use furikaerukoto_core::wake_phrase::{Download, MODEL, model_path};

use crate::model_file::{self, Partial};

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qbytearray.h");
        type QByteArray = cxx_qt_lib::QByteArray;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qproperty(QString, phrase, READ, CONSTANT)]
        #[qproperty(i32, total, READ, CONSTANT)]
        #[qproperty(QString, state, READ, NOTIFY)]
        #[qproperty(i32, received, READ, NOTIFY)]
        #[qproperty(QString, failure, READ, NOTIFY)]
        type WakeModel = super::WakeModelRust;

        /// Looks whether the model is there.
        #[qinvokable]
        fn refresh(self: Pin<&mut WakeModel>);
        /// Starts the download, unless one runs or none is needed.
        #[qinvokable]
        fn download(self: Pin<&mut WakeModel>);
        /// Stops the download and deletes what has arrived.
        #[qinvokable]
        fn cancel(self: Pin<&mut WakeModel>);
        /// Deletes the model.
        #[qinvokable]
        fn remove(self: Pin<&mut WakeModel>);

        /// From `model_download.cpp`: the next bytes.
        #[qinvokable]
        fn arrived(self: Pin<&mut WakeModel>, data: &QByteArray);
        /// From `model_download.cpp`: the end, with the reason if it failed.
        #[qinvokable]
        fn ended(self: Pin<&mut WakeModel>, error: &QString);
    }

    unsafe extern "C++" {
        include!("furikaerukoto-ui/cpp/model_download.h");
        /// Gets `url` and reports to `arrived` and `ended` on the Qt thread.
        fn start_model_download(model: Pin<&mut WakeModel>, url: &QString);
        /// Stops it; nothing is reported any more.
        fn stop_model_download(model: Pin<&mut WakeModel>);
    }

    impl cxx_qt::Threading for WakeModel {}
}

/// Backing data of [`qobject::WakeModel`].
pub struct WakeModelRust {
    /// What to say.
    phrase: QString,
    /// Size of the model in bytes.
    total: i32,
    /// [`Download::kind`]
    state: QString,
    /// Bytes so far.
    received: i32,
    /// Why the last download failed, or the model cannot be removed.
    failure: QString,
    download: Download,
    partial: Option<Partial>,
}

/// The model is far below 2 GB.
fn int(bytes: u64) -> i32 {
    i32::try_from(bytes).unwrap_or(i32::MAX)
}

impl Default for WakeModelRust {
    fn default() -> Self {
        let download = Download::default();
        Self {
            phrase: QString::from(MODEL.phrase),
            total: int(MODEL.size),
            state: QString::from(download.kind()),
            received: 0,
            failure: QString::default(),
            download,
            partial: None,
        }
    }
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

fn file() -> Result<PathBuf, String> {
    model_path(std::env::var_os("XDG_DATA_HOME"), std::env::var_os("HOME"))
        .ok_or_else(|| "cannot find the data folder: HOME is not set".to_owned())
}

impl qobject::WakeModel {
    fn refresh(self: Pin<&mut Self>) {
        let Ok(path) = file() else { return };
        if self.rust().partial.is_none() {
            model_file::remove_leftover(&path);
        }
        // Checking the whole file would hold up the window.
        let thread = self.qt_thread();
        std::thread::spawn(move || {
            let usable = model_file::usable(&path, &MODEL);
            // Fails only if the window is gone.
            let _ = thread.queue(move |mut model| {
                // It may have been removed meanwhile.
                let usable = usable && path.exists();
                model.as_mut().rust_mut().download.found(usable);
                model.show();
            });
        });
    }

    fn download(mut self: Pin<&mut Self>) {
        if !self.as_mut().rust_mut().download.start() {
            return;
        }
        match file().and_then(|path| Partial::create(&path)) {
            Ok(partial) => {
                self.as_mut().rust_mut().partial = Some(partial);
                self.as_mut().show();
                qobject::start_model_download(self, &QString::from(MODEL.url));
            }
            Err(e) => self.finish(Err(e)),
        }
    }

    fn cancel(mut self: Pin<&mut Self>) {
        if self.as_mut().rust_mut().download.cancel() {
            qobject::stop_model_download(self.as_mut());
            self.as_mut().rust_mut().partial = None;
            self.show();
        }
    }

    fn remove(mut self: Pin<&mut Self>) {
        self.as_mut().cancel();
        match file().and_then(|path| model_file::remove(&path)) {
            Ok(()) => {
                self.as_mut().rust_mut().download = Download::Missing;
                self.show();
            }
            Err(e) => {
                eprintln!("furikaerukoto-ui: wake phrase: {e}");
                set!(self, failure, failure_changed, QString::from(&e));
            }
        }
    }

    fn arrived(mut self: Pin<&mut Self>, data: &QByteArray) {
        let written = {
            let mut rust = self.as_mut().rust_mut();
            let rust = &mut *rust;
            let Some(partial) = &mut rust.partial else {
                return;
            };
            partial.write(data.as_slice()).and_then(|total| {
                if rust.download.arrived(total, &MODEL) {
                    Ok(())
                } else {
                    Err("the file is larger than expected".to_owned())
                }
            })
        };
        match written {
            Ok(()) => self.show(),
            Err(e) => {
                qobject::stop_model_download(self.as_mut());
                self.finish(Err(e));
            }
        }
    }

    fn ended(mut self: Pin<&mut Self>, error: &QString) {
        let partial = self.as_mut().rust_mut().partial.take();
        let result = match partial {
            Some(partial) if error.is_empty() => partial.finish(&MODEL),
            _ => Err(error.to_string()),
        };
        self.finish(result);
    }

    fn finish(mut self: Pin<&mut Self>, result: Result<(), String>) {
        if let Err(e) = &result {
            eprintln!("furikaerukoto-ui: wake phrase: the download failed: {e}");
        }
        self.as_mut().rust_mut().partial = None;
        self.as_mut().rust_mut().download.finished(result);
        self.show();
    }

    /// Copies the state to the properties, the state itself last.
    fn show(mut self: Pin<&mut Self>) {
        let download = self.rust().download.clone();
        set!(self, received, received_changed, int(download.received()));
        let failure = match &download {
            Download::Failed(reason) => QString::from(reason),
            _ => QString::default(),
        };
        set!(self, failure, failure_changed, failure);
        let state = QString::from(download.kind());
        set!(self, state, state_changed, state);
    }
}
