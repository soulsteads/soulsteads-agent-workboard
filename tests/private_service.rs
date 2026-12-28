#![cfg(target_os = "linux")]

#[path = "../src/test_support.rs"]
mod test_support;

use std::{
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn run(home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_soulsteads-workboard"))
        .env_clear()
        .env("HOME", home)
        .env("DISPLAY", ":99")
        .current_dir(home)
        .args(args)
        .output()
        .unwrap()
}

const INSTALL: &[&str] = &[
    "service",
    "install",
    "--user",
    "--private-executable",
    "--port",
    "8411",
];
const UNIT: &str = ".config/systemd/user/soulsteads-workboard.service";
const ROOT: &str = ".soulsteads/services/soulsteads-workboard";

fn preview(home: &Path) -> (String, PathBuf) {
    let result = run(home, &[INSTALL, &["--dry-run"]].concat());
    assert!(result.status.success(), "{result:?}");
    let unit = String::from_utf8(result.stdout).unwrap();
    let path = PathBuf::from(
        unit.split_once("ExecStart=\"")
            .unwrap()
            .1
            .split_once('"')
            .unwrap()
            .0,
    );
    assert!(path.starts_with(home.join(ROOT)));
    assert!(path.ends_with("soulsteads-workboard"));
    (unit, path)
}

#[test]
fn private_install_reuses_exact_bytes_after_removal_and_rejects_altered_units() {
    if rustix::process::geteuid().is_root() {
        return;
    }
    let dir = test_support::private_dir();
    let home = dir.path();
    let (unit, copy) = preview(home);
    assert_eq!(fs::read_dir(home).unwrap().count(), 0);
    let installed = run(home, INSTALL);
    assert!(installed.status.success(), "{installed:?}");
    assert_eq!(fs::read_to_string(home.join(UNIT)).unwrap(), unit);
    let meta = copy.metadata().unwrap();
    assert_eq!(meta.mode() & 0o777, 0o700);
    assert_eq!(meta.nlink(), 1);
    assert!(!run(home, INSTALL).status.success());
    fs::remove_file(home.join(UNIT)).unwrap();
    assert!(run(home, INSTALL).status.success());
    assert_eq!(copy.metadata().unwrap().ino(), meta.ino());
    assert_eq!(fs::read_to_string(home.join(UNIT)).unwrap(), unit);
    let bin = home.join(".soulsteads/bin");
    fs::create_dir(&bin).unwrap();
    let desktop = bin.join("soulsteads-workboard-desktop");
    fs::write(&desktop, "#!/bin/sh\nprintf '%s\\n' \"$@\"\n").unwrap();
    fs::set_permissions(&desktop, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(run(home, &["app"]).stdout, b"--port\n8411\n");
    fs::write(home.join(UNIT), unit.replace("8411", "8412")).unwrap();
    assert!(!run(home, &["app"]).status.success());
    fs::write(home.join(UNIT), unit).unwrap();
    fs::hard_link(&copy, home.join("extra")).unwrap();
    assert!(!run(home, &["app"]).status.success());
    fs::remove_file(home.join("extra")).unwrap();
    fs::write(&copy, b"substituted").unwrap();
    assert!(!run(home, &["app"]).status.success());
    fs::remove_file(home.join(UNIT)).unwrap();
    assert!(!run(home, INSTALL).status.success());
    assert_eq!(fs::read(copy).unwrap(), b"substituted");
    assert!(!home.join(UNIT).exists());
}

#[test]
fn private_install_never_adopts_a_link_or_overwrites_an_existing_unit() {
    if rustix::process::geteuid().is_root() {
        return;
    }
    let dir = test_support::private_dir();
    let home = dir.path();
    let unit = home.join(UNIT);
    fs::create_dir_all(unit.parent().unwrap()).unwrap();
    fs::write(&unit, b"unrelated").unwrap();
    assert!(!run(home, INSTALL).status.success());
    assert_eq!(fs::read(&unit).unwrap(), b"unrelated");
    assert!(!home.join(ROOT).exists());
    fs::remove_file(&unit).unwrap();
    fs::create_dir(home.join(".soulsteads")).unwrap();
    fs::set_permissions(home.join(".soulsteads"), fs::Permissions::from_mode(0o700)).unwrap();
    symlink(home, home.join(".soulsteads/services")).unwrap();
    assert!(!run(home, INSTALL).status.success());
    assert!(!home.join("soulsteads-workboard").exists());
    assert!(!unit.exists());
    assert!(
        !run(
            home,
            &[
                "service",
                "install",
                "--private-executable",
                "--system",
                "--run-as",
                "nobody",
                "--dry-run"
            ]
        )
        .status
        .success()
    );
}

#[test]
fn explicit_database_keeps_non_writable_shared_ancestors_and_private_children() {
    if rustix::process::geteuid().is_root() {
        return;
    }
    let dir = test_support::private_dir();
    let home = dir.path();
    let suite = home.join(".soulsteads");
    fs::create_dir(&suite).unwrap();
    let database = home.join("explicit.sqlite3");
    let args = &[INSTALL, &["--db", database.to_str().unwrap()]].concat();
    fs::set_permissions(&suite, fs::Permissions::from_mode(0o775)).unwrap();
    assert!(!run(home, args).status.success());
    assert!(!home.join(UNIT).exists());
    assert!(!home.join(ROOT).exists());
    fs::set_permissions(&suite, fs::Permissions::from_mode(0o755)).unwrap();
    let installed = run(home, args);
    assert!(installed.status.success(), "{installed:?}");
    assert_eq!(suite.metadata().unwrap().mode() & 0o777, 0o755);
    assert_eq!(home.join(ROOT).metadata().unwrap().mode() & 0o777, 0o700);
    assert!(!database.exists());
}

#[test]
fn direct_previews_preserve_linuxbrew_reattachment_and_literal_database_arguments() {
    if rustix::process::geteuid().is_root() {
        return;
    }
    let dir = test_support::private_dir();
    let home = dir.path();
    let database = home.join(ROOT).join("board.sqlite3");
    let args = [
        "--db",
        database.to_str().unwrap(),
        "service",
        "install",
        "--user",
    ];
    let preview = || {
        let result = run(home, &[&args[..], &["--dry-run"]].concat());
        assert!(result.status.success(), "{result:?}");
        String::from_utf8(result.stdout).unwrap()
    };
    let unit = preview();
    assert!(run(home, &args).status.success());
    assert_eq!(preview(), unit);
    assert!(!home.join(ROOT).exists());
    let old = "/home/linuxbrew/.linuxbrew/Cellar/soulsteads-agent-workboard/0.5.0/bin/soulsteads-workboard";
    let direct = env!("CARGO_BIN_EXE_soulsteads-workboard");
    let original = unit.replacen(direct, old, 1);
    assert_ne!(original, unit);
    fs::write(home.join(UNIT), &original).unwrap();
    // The owner-run reattachment helper compares the ordinary preview against
    // the stopped unit before moving that original to a private backup.
    assert_eq!(preview(), unit);
    assert_eq!(fs::read_to_string(home.join(UNIT)).unwrap(), original);
    assert!(!home.join(ROOT).exists());
}
