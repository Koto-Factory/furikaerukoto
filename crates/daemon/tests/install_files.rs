//! The files the Arch package installs agree with each other and with the
//! daemon's identity (ADR 0001, 0005, 0010; #18, #28). No systemd needed.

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

/// The save popup runs in the app since ADR 0014: no unit of its own.
const OLD_POPUP_UNIT: &str = "furikaerukoto-popup.service";

/// The `=`-separated values of `key`, split on spaces.
fn words(text: &str, key: &str) -> Vec<String> {
    value(text, key)
        .split_whitespace()
        .map(str::to_owned)
        .collect()
}

#[test]
fn the_popup_has_no_unit_of_its_own() {
    assert!(!repo().join("data/systemd").join(OLD_POPUP_UNIT).exists());
    let daemon = read(&format!("data/systemd/{}", unit_name()));
    assert!(!words(&daemon, "Wants").contains(&OLD_POPUP_UNIT.to_owned()));
    assert!(!read("packaging/arch/PKGBUILD").contains("popup.service"));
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
fn unit_restarts_on_failure_and_ends_with_the_session() {
    let unit = read(&format!("data/systemd/{}", unit_name()));
    assert_eq!(value(&unit, "Restart"), "on-failure");
    assert_eq!(value(&unit, "PartOf"), "graphical-session.target");
    // Activation without a Wayland session is skipped, not a daemon that
    // sits in `error`. Desktops that never start graphical-session.target
    // (Cutefish) still get the daemon (ADR 0016).
    assert_eq!(value(&unit, "ConditionEnvironment"), "WAYLAND_DISPLAY");
    assert!(
        entries(&unit).iter().all(|(k, _)| k != "Requisite"),
        "Requisite= blocks desktops without graphical-session.target"
    );
    let burst: u32 = value(&unit, "StartLimitBurst").parse().unwrap();
    assert!(burst <= 5, "a crash loop must stop early");
}

/// The app starts with the desktop, not the daemon (ADR 0014): the unit
/// cannot be enabled, and the package turns nothing on for every user.
#[test]
fn nothing_starts_at_login_by_itself() {
    let unit = read(&format!("data/systemd/{}", unit_name()));
    assert!(!unit.lines().any(|l| l.trim() == "[Install]"), "{unit}");
    let pkgbuild = read("packaging/arch/PKGBUILD");
    assert!(!pkgbuild.contains("autostart"));
    let hook = read("packaging/arch/furikaerukoto.install");
    assert!(!hook.contains("--user enable"), "{hook}");
    assert!(hook.contains("Start with the desktop"));
}

/// An old install may still have the unit enabled; the upgrade says how to
/// turn that off.
#[test]
fn the_upgrade_hook_disables_the_old_unit() {
    let hook = read("packaging/arch/furikaerukoto.install");
    let upgrade = hook
        .split("post_upgrade()")
        .nth(1)
        .and_then(|s| s.split("\n}").next())
        .expect("post_upgrade");
    assert!(upgrade.contains("systemctl --user disable $_unit"));
    assert!(hook.contains(&format!("_unit={}", unit_name())));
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
    assert_eq!(entries, [unit_name()]);
}

/// A command in `dir` whose git sees neither the user's config nor the
/// `GIT_DIR` of a hook that runs the tests.
fn isolated(program: &str, dir: &Path) -> Command {
    let mut command = Command::new(program);
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("GIT_") {
            command.env_remove(name);
        }
    }
    command
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1");
    command
}

fn stdout(command: &mut Command) -> String {
    let out = command
        .output()
        .unwrap_or_else(|e| panic!("{command:?}: {e}"));
    assert!(
        out.status.success(),
        "{command:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

/// The wake phrase models are released from this repository too, under tags
/// of their own (ADR 0025).
#[test]
fn the_package_version_ignores_the_tags_of_the_models() {
    let tmp = Path::new(env!("CARGO_TARGET_TMPDIR")).join("pkgver");
    let _ = std::fs::remove_dir_all(&tmp);
    let checkout = tmp.join("checkout");
    let exported = tmp.join("src/furikaerukoto");
    std::fs::create_dir_all(&checkout).unwrap();
    std::fs::create_dir_all(&exported).unwrap();

    let git = |args: &[&str]| {
        let identity = ["-c", "user.name=test", "-c", "user.email=test@localhost"];
        stdout(isolated("git", &checkout).args(identity).args(args))
    };
    let commit = || git(&["commit", "--quiet", "--allow-empty", "--message", "change"]);
    git(&["init", "--quiet"]);
    commit();
    git(&["tag", "--annotate", "--message", "release", "v1.2.3"]);
    commit();
    git(&["tag", "wakeword-models-0.0.1"]);
    commit();
    git(&[
        "tag",
        "--annotate",
        "--message",
        "models",
        "wakeword-models-0.0.2",
    ]);
    commit();
    // What `prepare()` leaves for `pkgver()`.
    std::fs::write(exported.join(".commit"), git(&["rev-parse", "HEAD"])).unwrap();

    let version = stdout(
        isolated("bash", &tmp)
            .args(["-euc", "source \"$1\"; pkgver", "bash"])
            .arg(repo().join("packaging/arch/PKGBUILD"))
            .env("srcdir", tmp.join("src"))
            .env("startdir", &checkout),
    );
    let hash = git(&["rev-parse", "--short=7", "HEAD"]);
    assert_eq!(version, format!("1.2.3.r3.g{hash}"));
}

/// Fails without bash too: the packages cannot be built without it.
#[test]
fn packaging_scripts_are_valid_bash() {
    for file in [
        "packaging/arch/PKGBUILD",
        "packaging/arch/furikaerukoto.install",
        "packaging/debian/build-deb.sh",
    ] {
        let out = Command::new("bash")
            .arg("-n")
            .arg(repo().join(file))
            .output()
            .unwrap_or_else(|e| panic!("bash: {e}"));
        assert!(
            out.status.success(),
            "{file}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
