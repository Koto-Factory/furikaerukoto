//! The files the Arch package installs agree with each other and with the
//! daemon's identity (ADR 0001, 0005, 0010; #18, #28). No systemd needed.

use std::path::{Path, PathBuf};
use std::process::Command;

use furikaerukoto_daemon::{BUS_NAME, POPUP_BUS_NAME};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &str) -> String {
    std::fs::read_to_string(repo().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// `key=value` lines, comments and sections skipped.
fn entries(text: &str) -> Vec<(String, String)> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.starts_with('#') && !l.starts_with('['))
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
        .collect()
}

fn value(text: &str, key: &str) -> String {
    let found: Vec<String> = entries(text)
        .into_iter()
        .filter(|(k, _)| k == key)
        .map(|(_, v)| v)
        .collect();
    assert_eq!(found.len(), 1, "{key}: {found:?}");
    found[0].clone()
}

fn unit_name() -> String {
    format!("app-{BUS_NAME}.service")
}

/// The popup process's unit (ADR 0013). Not `app-<ID>`: it opens no portal,
/// and a second `app-fyi.yoroi.Furikaerukoto…` unit would make the portal's
/// cgroup lookup ambiguous.
const POPUP_UNIT: &str = "furikaerukoto-popup.service";

/// The `=`-separated values of `key`, split on spaces.
fn words(text: &str, key: &str) -> Vec<String> {
    value(text, key)
        .split_whitespace()
        .map(str::to_owned)
        .collect()
}

#[test]
fn the_daemon_brings_the_popup_along() {
    let daemon = read(&format!("data/systemd/{}", unit_name()));
    assert!(words(&daemon, "Wants").contains(&POPUP_UNIT.to_owned()));
    let popup = read(&format!("data/systemd/{POPUP_UNIT}"));
    assert_eq!(
        value(&popup, "ExecStart"),
        "\"@bindir@/furikaerukoto-ui\" --popup"
    );
    // Stopped and restarted with the daemon; after it, so its first read
    // finds the daemon on the bus.
    assert_eq!(words(&popup, "PartOf"), [unit_name()]);
    assert!(words(&popup, "After").contains(&unit_name()));
    assert_eq!(value(&popup, "Requisite"), "graphical-session.target");
    // Exit 0 (no layer-shell, duplicate) must not be restarted.
    assert_eq!(value(&popup, "Restart"), "on-failure");
    // Its bus name comes and goes with `[popup] enabled`: no Type=dbus.
    assert!(!popup.contains("BusName"), "{popup}");
    assert!(
        popup.contains(POPUP_BUS_NAME),
        "the unit says which name it owns"
    );
}

#[test]
fn unit_is_named_for_the_app_id_and_owns_the_bus_name() {
    let unit = read(&format!("data/systemd/{}", unit_name()));
    assert_eq!(value(&unit, "Type"), "dbus");
    assert_eq!(value(&unit, "BusName"), BUS_NAME);
    assert_eq!(
        value(&unit, "ExecStart"),
        "\"@bindir@/furikaerukoto-daemon\""
    );
}

#[test]
fn unit_restarts_on_failure_and_starts_with_the_session() {
    let unit = read(&format!("data/systemd/{}", unit_name()));
    assert_eq!(value(&unit, "Restart"), "on-failure");
    assert_eq!(value(&unit, "WantedBy"), "graphical-session.target");
    assert_eq!(value(&unit, "PartOf"), "graphical-session.target");
    // D-Bus activation without a session must fail, not start a daemon
    // that sits in `error` (ADR 0006).
    assert_eq!(value(&unit, "Requisite"), "graphical-session.target");
    let burst: u32 = value(&unit, "StartLimitBurst").parse().unwrap();
    assert!(burst <= 5, "a crash loop must stop early");
}

#[test]
fn dbus_activation_goes_through_the_unit() {
    let service = read(&format!("data/dbus/{BUS_NAME}.service"));
    assert_eq!(value(&service, "Name"), BUS_NAME);
    assert_eq!(value(&service, "SystemdService"), unit_name());
    assert_eq!(value(&service, "Exec"), "\"@bindir@/furikaerukoto-daemon\"");
}

#[test]
fn desktop_template_is_named_for_the_app_id() {
    let desktop = read(&format!("data/{BUS_NAME}.desktop.in"));
    assert_eq!(value(&desktop, "Type"), "Application");
}

/// The entry names the app's own icon, installed under the app ID into the
/// hicolor theme, where icon lookup finds it.
#[test]
fn desktop_entry_uses_the_app_icon() {
    let desktop = read(&format!("data/{BUS_NAME}.desktop.in"));
    assert_eq!(value(&desktop, "Icon"), BUS_NAME);
    let icon = read(&format!("data/icons/hicolor/scalable/apps/{BUS_NAME}.svg"));
    assert!(icon.trim_start().starts_with("<svg"), "{icon}");
}

const BINARIES: [&str; 3] = ["furikaerukoto", "furikaerukoto-daemon", "furikaerukoto-ui"];

/// Runs the PKGBUILD's `package()` against fake release binaries and
/// returns the package root. No cargo build, no makepkg, no root.
fn packaged(name: &str) -> PathBuf {
    let tmp = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("pkg-{name}"));
    let _ = std::fs::remove_dir_all(&tmp);
    let checkout = tmp.join("src/furikaerukoto");
    let release = checkout.join("target/release");
    std::fs::create_dir_all(&release).unwrap();
    std::fs::create_dir_all(checkout.join("crates/ui/fonts")).unwrap();
    std::os::unix::fs::symlink(repo().join("data"), checkout.join("data")).unwrap();
    std::os::unix::fs::symlink(
        repo().join("crates/ui/fonts/OFL.txt"),
        checkout.join("crates/ui/fonts/OFL.txt"),
    )
    .unwrap();
    for bin in BINARIES {
        std::fs::write(release.join(bin), "#!/bin/sh\n").unwrap();
    }
    let pkgdir = tmp.join("pkg");
    std::fs::create_dir_all(&pkgdir).unwrap();

    let out = Command::new("bash")
        .args(["-euc", "source \"$1\"; cd \"$srcdir\"; package", "bash"])
        .arg(repo().join("packaging/arch/PKGBUILD"))
        .env("srcdir", tmp.join("src"))
        .env("pkgdir", &pkgdir)
        .env("startdir", repo().join("packaging/arch"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "package() failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    pkgdir
}

fn installed(pkgdir: &Path, path: &str) -> String {
    std::fs::read_to_string(pkgdir.join(path.trim_start_matches('/')))
        .unwrap_or_else(|e| panic!("{path} not packaged: {e}"))
}

/// A program named in an installed file must be in the package.
fn assert_packaged_program(pkgdir: &Path, quoted: &str) {
    let program = quoted.trim_matches('"');
    assert!(program.starts_with("/usr/bin/"), "{quoted}");
    let meta = std::fs::metadata(pkgdir.join(program.trim_start_matches('/')))
        .unwrap_or_else(|e| panic!("{program} not packaged: {e}"));
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(meta.permissions().mode() & 0o777, 0o755, "{program}");
}

#[test]
fn package_installs_binaries_and_data_files_under_usr() {
    let pkgdir = packaged("layout");
    for bin in BINARIES {
        assert_packaged_program(&pkgdir, &format!("/usr/bin/{bin}"));
    }
    let unit = installed(&pkgdir, &format!("/usr/lib/systemd/user/{}", unit_name()));
    let dbus = installed(
        &pkgdir,
        &format!("/usr/share/dbus-1/services/{BUS_NAME}.service"),
    );
    let desktop = installed(
        &pkgdir,
        &format!("/usr/share/applications/{BUS_NAME}.desktop"),
    );
    installed(
        &pkgdir,
        &format!("/usr/share/icons/hicolor/scalable/apps/{BUS_NAME}.svg"),
    );
    installed(&pkgdir, "/usr/share/licenses/furikaerukoto-git/OFL.txt");
    let popup = installed(&pkgdir, &format!("/usr/lib/systemd/user/{POPUP_UNIT}"));
    assert!(!popup.contains("@bindir@"), "{popup}");
    assert_eq!(
        value(&popup, "ExecStart"),
        "\"/usr/bin/furikaerukoto-ui\" --popup"
    );

    for text in [&unit, &dbus, &desktop] {
        assert!(!text.contains("@bindir@"), "{text}");
    }
    // The portal rejects the app ID unless Exec names an installed
    // program (ADR 0005); the menu entry opens the window.
    assert_eq!(value(&desktop, "Exec"), "\"/usr/bin/furikaerukoto-ui\"");
    assert_eq!(
        value(&unit, "ExecStart"),
        "\"/usr/bin/furikaerukoto-daemon\""
    );
    assert_eq!(value(&dbus, "Exec"), "\"/usr/bin/furikaerukoto-daemon\"");
    for exec in [
        value(&desktop, "Exec"),
        value(&unit, "ExecStart"),
        value(&dbus, "Exec"),
    ] {
        assert_packaged_program(&pkgdir, &exec);
    }
}

/// The package must not enable or start the unit: starting it records and
/// may open the screen picker (ADR 0010).
#[test]
fn package_ships_no_enablement_symlinks() {
    let pkgdir = packaged("no-enable");
    let user_units = pkgdir.join("usr/lib/systemd/user");
    let mut entries: Vec<String> = std::fs::read_dir(&user_units)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    entries.sort();
    assert_eq!(entries, [unit_name(), POPUP_UNIT.to_owned()]);
}

#[test]
fn pkgbuild_and_install_hook_are_valid_bash() {
    for file in [
        "packaging/arch/PKGBUILD",
        "packaging/arch/furikaerukoto.install",
    ] {
        let out = Command::new("bash")
            .arg("-n")
            .arg(repo().join(file))
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{file}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
