//! `SaveNotice` in the QML module: the texts of the save popup (#68). Until
//! the backend shows it on real saves (#70), only the `--demo-popup` preview
//! feeds it.

// cxx-qt generates `unsafe` FFI glue; see `bridge.rs`. No hand-written
// unsafe code here.
#![allow(unsafe_code)]
// The generated constructor boxes the (small) Rust struct.
#![allow(clippy::unnecessary_box_returns)]

use std::pin::Pin;

use cxx_qt::CxxQtType;

use cxx_qt_lib::QString;

use crate::demo::sample_results;
use crate::popup::{SaveResult, popup_view};

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qproperty(bool, failed, READ, NOTIFY)]
        #[qproperty(QString, title, READ, NOTIFY)]
        #[qproperty(QString, detail, READ, NOTIFY)]
        #[qproperty(QString, place, READ, NOTIFY)]
        type SaveNotice = super::SaveNoticeRust;

        /// Shows sample result `index` (cycling); for the preview only.
        #[qinvokable]
        fn show_sample(self: Pin<&mut SaveNotice>, index: i32);

        /// A new result arrived; the popup shows itself.
        #[qsignal]
        fn arrived(self: Pin<&mut SaveNotice>);
    }
}

/// Backing data of [`qobject::SaveNotice`].
#[derive(Default)]
pub struct SaveNoticeRust {
    failed: bool,
    title: QString,
    detail: QString,
    place: QString,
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

impl qobject::SaveNotice {
    fn show_sample(self: Pin<&mut Self>, index: i32) {
        let home = std::env::var("HOME").ok();
        let dir = format!("{}/Videos/Clips", home.as_deref().unwrap_or(""));
        let samples = sample_results(&dir);
        let i = usize::try_from(index).unwrap_or(0) % samples.len();
        self.show(&samples[i], home.as_deref());
    }

    fn show(mut self: Pin<&mut Self>, result: &SaveResult, home: Option<&str>) {
        let v = popup_view(result, home);
        set!(self, failed, failed_changed, v.failed);
        set!(self, title, title_changed, QString::from(&v.title));
        set!(self, detail, detail_changed, QString::from(&v.detail));
        set!(self, place, place_changed, QString::from(&v.place));
        self.arrived();
    }
}
