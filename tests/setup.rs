use serde_json::{Value, json};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::process::{Command, Output, Stdio};

fn cli(db: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_soulsteads-workboard"));
    command
        .env_remove("WORKBOARD_API_KEY")
        .env_remove("WORKBOARD_ACTOR")
        .arg("--db")
        .arg(db);
    command
}

fn parse(output: Output) -> Value {
    assert!(output.status.success());
    serde_json::from_slice(&output.stdout).expect("valid JSON")
}

#[test]
fn setup_is_private_and_does_not_modify_an_existing_board() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("board.sqlite3");
    let first = parse(cli(&db).arg("setup").output().unwrap());
    assert_eq!(first["created"], true);
    assert_eq!(first["project"], "LOCAL");
    assert_eq!(
        std::fs::metadata(&db).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let key = first["api_key"].as_str().expect("key");
    assert!(!key.is_empty());
    let result = parse(
        cli(&db)
            .env("WORKBOARD_API_KEY", key)
            .arg("run")
            .arg(
                json!({"op":"issue_create","project":"LOCAL","kind":"task","title":"First task"})
                    .to_string(),
            )
            .output()
            .unwrap(),
    );
    assert_eq!(result["ok"], true);

    let before = std::fs::read(&db).unwrap();
    let again = parse(cli(&db).arg("setup").output().unwrap());
    assert_eq!(again["created"], false);
    assert!(again.get("api_key").is_none());
    assert_eq!(std::fs::read(&db).unwrap(), before);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn setup_requires_local_operator_mode_and_does_not_follow_symlinks() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("board.sqlite3");
    assert!(
        !cli(&db)
            .env("WORKBOARD_API_KEY", "not-a-real-key")
            .arg("setup")
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(!db.exists());
    symlink(dir.path().join("missing"), &db).unwrap();
    assert!(!cli(&db).arg("setup").output().unwrap().status.success());
    assert!(!dir.path().join("missing").exists());
}

#[test]
fn concurrent_setup_issues_exactly_one_key() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("board.sqlite3");
    let start = || {
        cli(&db)
            .arg("setup")
            .stdout(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let children = [start(), start()];
    let results = children.map(|child| parse(child.wait_with_output().unwrap()));
    assert_eq!(
        results
            .iter()
            .filter(|result| result["created"] == true)
            .count(),
        1
    );
    assert_eq!(
        results
            .iter()
            .filter(|result| result.get("api_key").is_some())
            .count(),
        1
    );
}

#[test]
fn foreground_refuses_invalid_account_paths_before_publishing_a_board() {
    if rustix::process::geteuid().is_root() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("board.sqlite3");
    let shared = dir.path().join("shared");
    std::fs::create_dir(&shared).unwrap();
    std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o777)).unwrap();
    let linked = dir.path().join("linked");
    symlink(&shared, &linked).unwrap();
    for accounts in [
        dir.path().join("missing/humans"),
        shared.join("humans"),
        linked.join("humans"),
        db.clone(),
    ] {
        let mut command = cli(&db);
        for key in [
            "WORKBOARD_MANAGER_SOCKET",
            "WORKBOARD_DASHBOARD_VIEWER_KEY_SHA256",
            "WORKBOARD_ACTIVITY_ADMIN_KEY_SHA256",
            "SSH_CONNECTION",
            "SSH_CLIENT",
            "SSH_TTY",
        ] {
            command.env_remove(key);
        }
        let result = command
            .arg("--human-auth-dir")
            .arg(&accounts)
            .args(["setup", "--foreground", "--port", "0"])
            .output()
            .unwrap();
        assert!(!result.status.success());
        assert!(!db.exists(), "failed setup must permit a clean retry");
        assert!(!accounts.exists());
        assert!(!String::from_utf8_lossy(&result.stdout).contains("api_key"));
    }
}

#[test]
fn implicit_user_setup_uses_only_private_soulsteads_paths_and_explicit_override_still_works() {
    if unsafe { libc::geteuid() } == 0 {
        return;
    }
    let home = tempfile::tempdir().unwrap();
    let command = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_soulsteads-workboard"));
        command
            .env("HOME", home.path())
            .env_remove("WORKBOARD_DB")
            .env_remove("WORKBOARD_API_KEY")
            .current_dir(home.path());
        command
    };
    let output = parse(command().arg("schema").output().unwrap());
    assert!(output.is_object());
    assert!(!home.path().join(".soulsteads").exists());
    let target = home.path().join(".soulsteads/workboard/workboard.sqlite3");
    let first = parse(command().arg("setup").output().unwrap());
    assert_eq!(first["created"], true);
    assert_eq!(first["database"].as_str(), target.to_str());
    assert_eq!(
        std::fs::metadata(&target).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(
        std::fs::metadata(target.parent().unwrap())
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    assert!(!home.path().join("workboard.sqlite3").exists());
    let before = std::fs::read(&target).unwrap();
    let again = parse(command().arg("setup").output().unwrap());
    assert_eq!(again["created"], false);
    assert_eq!(std::fs::read(&target).unwrap(), before);
    let another = home.path().join("explicit.sqlite3");
    let explicit = parse(
        command()
            .env("WORKBOARD_DB", &another)
            .arg("setup")
            .output()
            .unwrap(),
    );
    assert_eq!(explicit["database"].as_str(), another.to_str());
    assert_eq!(std::fs::read(&target).unwrap(), before);
}

#[test]
fn implicit_default_rejects_linked_suite_directory_without_creating_board() {
    if unsafe { libc::geteuid() } == 0 {
        return;
    }
    let home = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    symlink(outside.path(), home.path().join(".soulsteads")).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_soulsteads-workboard"))
        .env("HOME", home.path())
        .env_remove("WORKBOARD_DB")
        .env_remove("WORKBOARD_API_KEY")
        .arg("setup")
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 0);
}
