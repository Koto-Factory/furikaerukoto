//! Where the app's own program is, to start it again: as the window (ADR
//! 0015) and from the autostart entry (#84).

use std::io;
use std::path::PathBuf;

/// The program this process runs, at the path that starts it again.
///
/// # Errors
/// The path cannot be read.
pub fn current_program() -> io::Result<PathBuf> {
    std::env::current_exe().map(installed_program)
}

/// The program at `exe` (`/proc/self/exe`). After an upgrade replaced a
/// running program, Linux reports its old path with ` (deleted)` appended;
/// the new one is at the path without it.
fn installed_program(exe: PathBuf) -> PathBuf {
    match exe.to_str().and_then(|p| p.strip_suffix(" (deleted)")) {
        Some(path) => path.into(),
        None => exe,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn a_program_replaced_by_an_upgrade_keeps_its_path() {
        let program = |p: &str| installed_program(p.into());
        let path = "/usr/bin/furikaerukoto-ui";
        assert_eq!(program(path), Path::new(path));
        assert_eq!(
            program("/usr/bin/furikaerukoto-ui (deleted)"),
            Path::new(path)
        );
    }
}
