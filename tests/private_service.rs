#![cfg(target_os = "linux")]

#[path = "../src/test_support.rs"]
mod test_support;

use std::{
    fs,
    os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::{Command, Output},
};

// A build under umask 0002 can be group-writable. Model the permissions
// of a private installation without changing the shared Cargo artifact.
fn fixture() -> tempfile::TempDir {
    let dir = test_support::private_dir();
    let binary = dir.path().join("soulsteads-workboard");
    // A parallel fork can inherit a writer held by this test process and
    // cause ETXTBSY on exec. Only the completed install child opens it.
    let status = Command::new("install")
        .args([
            "-m",
            "700",
            "--",
            env!("CARGO_BIN_EXE_soulsteads-workboard"),
        ])
        .arg(binary)
        .status()
        .unwrap();
    assert!(status.success());
    fs::DirBuilder::new()
        .mode(0o700)
        .create(dir.path().join("home"))
        .unwrap();
    dir
}

fn run(home: &Path, args: &[&str]) -> Output {
    Command::new(home.with_file_name("soulsteads-workboard"))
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
    let dir = fixture();
    let home = &dir.path().join("home");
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
    fs::DirBuilder::new().mode(0o700).create(&bin).unwrap();
    let desktop = bin.join("soulsteads-workboard-desktop");
    let sentinel = home.join("legacy-desktop-launched");
    fs::write(
        &desktop,
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$HOME/legacy-desktop-launched\"\n",
    )
    .unwrap();
    fs::set_permissions(&desktop, fs::Permissions::from_mode(0o700)).unwrap();
    let opened = run(home, &["app"]);
    assert!(opened.status.success(), "{opened:?}");
    assert_eq!(
        opened.stdout,
        b"Open http://127.0.0.1:8411/ in your browser.\n"
    );
    assert!(!sentinel.exists());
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
    assert!(!sentinel.exists());
}

#[test]
fn private_install_refuses_a_group_writable_source() {
    if rustix::process::geteuid().is_root() {
        return;
    }
    let dir = fixture();
    let home = &dir.path().join("home");
    let binary = dir.path().join("soulsteads-workboard");
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o775)).unwrap();
    assert!(!run(home, INSTALL).status.success());
    assert_eq!(fs::read_dir(home).unwrap().count(), 0);
    assert_eq!(binary.metadata().unwrap().mode() & 0o777, 0o775);
}

#[test]
fn private_install_never_adopts_a_link_or_overwrites_an_existing_unit() {
    if rustix::process::geteuid().is_root() {
        return;
    }
    let dir = fixture();
    let home = &dir.path().join("home");
    let unit = home.join(UNIT);
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(unit.parent().unwrap())
        .unwrap();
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
    let dir = fixture();
    let home = &dir.path().join("home");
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
    let dir = fixture();
    let home = &dir.path().join("home");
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
    let direct = dir.path().join("soulsteads-workboard");
    let original = unit.replacen(direct.to_str().unwrap(), old, 1);
    assert_ne!(original, unit);
    fs::write(home.join(UNIT), &original).unwrap();
    // The owner-run reattachment helper compares the ordinary preview against
    // the stopped unit before moving that original to a private backup.
    assert_eq!(preview(), unit);
    assert_eq!(fs::read_to_string(home.join(UNIT)).unwrap(), original);
    assert!(!home.join(ROOT).exists());
}

#[test]
fn private_service_status_explains_missing_verification_material() {
    use sha2::{Digest, Sha256};

    if rustix::process::geteuid().is_root() {
        return;
    }
    let dir = fixture();
    let home = &dir.path().join("home");
    let (unit, copy) = preview(home);
    assert!(run(home, INSTALL).status.success());
    let archive = copy.with_file_name(format!("{:x}.service", Sha256::digest(unit.as_bytes())));
    let check_error = |reason: &str| {
        let result = run(home, &["service", "status", "--json"]);
        assert!(!result.status.success());
        let response: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
        let message = response["error"]["message"].as_str().unwrap();
        assert!(message.starts_with(reason), "{message}");
        assert!(!message.contains(home.to_str().unwrap()));
        assert!(!message.contains("8412"));
    };
    let unmatched = "The private service unit has no matching archive.";
    fs::write(home.join(UNIT), unit.replace("8411", "8412")).unwrap();
    check_error(unmatched);
    fs::write(home.join(UNIT), unit).unwrap();
    for (path, reason) in [
        (archive, unmatched),
        (copy, "The private service executable is missing."),
    ] {
        let saved = dir.path().join("saved");
        fs::rename(&path, &saved).unwrap();
        check_error(reason);
        fs::rename(saved, path).unwrap();
    }
}
