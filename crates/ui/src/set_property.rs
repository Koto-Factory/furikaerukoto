//! How the bridges set their read-only properties.

/// Sets a read-only property and emits its `…Changed` signal if the value
/// changed. cxx-qt generates setters only for writable properties, and QML
/// must not write these.
macro_rules! set {
    ($obj:ident, $field:ident, $changed:ident, $value:expr) => {{
        let value = $value;
        if $obj.rust().$field != value {
            $obj.as_mut().rust_mut().$field = value;
            $obj.as_mut().$changed();
        }
    }};
}
pub(crate) use set;
