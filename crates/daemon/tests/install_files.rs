//! The files `scripts/install-user.sh` installs agree with each other and
//! with the daemon's identity (ADR 0001, 0005; #18). No systemd needed.

use std::path::{Path, PathBuf};
use std::process::Command;

use furikaerukoto_daemon::BUS_NAME;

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

#[test]
fn install_script_is_valid_shell() {
    let script = repo().join("scripts/install-user.sh");
    let out = Command::new("sh").arg("-n").arg(&script).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = std::fs::read_to_string(&script).unwrap();
    for path in [
        "$REPO/data/$APP_ID.desktop.in",
        "$REPO/data/systemd/$UNIT",
        "$REPO/data/dbus/$APP_ID.service",
        "$REPO/data/icons/hicolor/scalable/apps/$APP_ID.svg",
    ] {
        assert!(text.contains(path), "script does not install {path}");
    }
}

/// Without the UI the entry must still name an installed program, or the
/// portal rejects the app ID (ADR 0005); it is hidden then. Runs the same
/// sed script `install-user.sh` applies.
#[test]
fn entry_without_ui_execs_the_daemon_hidden() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    let template = read(&format!("data/{BUS_NAME}.desktop.in")).replace("@bindir@", "/my bin");
    let mut sed = std::process::Command::new("sed")
        .args(["-f", &format!("{root}/scripts/desktop-without-ui.sed")])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("sed");
    std::io::Write::write_all(&mut sed.stdin.take().unwrap(), template.as_bytes()).unwrap();
    let out = sed.wait_with_output().unwrap();
    assert!(out.status.success());
    let entry = String::from_utf8(out.stdout).unwrap();

    let lines: Vec<&str> = entry.lines().collect();
    let exec: Vec<&&str> = lines.iter().filter(|l| l.starts_with("Exec=")).collect();
    assert_eq!(exec, [&"Exec=\"/my bin/furikaerukoto-daemon\""], "{entry}");
    assert_eq!(
        lines.iter().filter(|l| **l == "NoDisplay=true").count(),
        1,
        "{entry}"
    );
    assert_eq!(lines[0], "[Desktop Entry]");
    assert_eq!(
        lines[1], "NoDisplay=true",
        "inside [Desktop Entry]: {entry}"
    );
    assert!(!entry.contains("StartupNotify"), "{entry}");
}
