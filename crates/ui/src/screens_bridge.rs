//! The desktop's screens, from Qt (ADR 0029).

// cxx-qt generates `unsafe` FFI glue; see `bridge.rs`. No hand-written
// unsafe code here.
#![allow(unsafe_code)]

use furikaerukoto_core::source::Screen;

#[cxx_qt::bridge]
mod ffi {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qrect.h");
        type QRect = cxx_qt_lib::QRect;

        include!("furikaerukoto-ui/cpp/screens.h");
        fn screen_count() -> i32;
        fn screen_name(index: i32) -> QString;
        fn screen_model(index: i32) -> QString;
        fn screen_geometry(index: i32) -> QRect;
    }
}

/// The screens there are now. Call it on the GUI thread.
pub fn screens() -> Vec<Screen> {
    (0..ffi::screen_count())
        .map(|i| {
            let r = ffi::screen_geometry(i);
            Screen {
                name: ffi::screen_name(i).to_string(),
                model: ffi::screen_model(i).to_string(),
                position: (r.x(), r.y()),
                size: (r.width(), r.height()),
            }
        })
        .collect()
}
