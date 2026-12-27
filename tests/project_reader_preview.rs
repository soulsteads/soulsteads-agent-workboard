#![cfg(feature = "human-project-reader-preview")]
use agent_workboard::accounts::project_reader_preview::ProjectReaderPreview;
use std::{
    io::Write,
    os::unix::fs::PermissionsExt,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

#[test]
fn actual_product_entrypoints_refuse_preview_database_even_when_feature_enabled() {
    let root = tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir_in(std::env::current_dir().unwrap())
        .unwrap();
    let preview_dir = root.path().join("preview");
    std::fs::create_dir(&preview_dir).unwrap();
    std::fs::set_permissions(&preview_dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    let password = "Synthetic isolated preview administrator";
    ProjectReaderPreview::create(&preview_dir, "admin", password).unwrap();
    let snapshot = std::fs::read(preview_dir.join("accounts.sqlite3")).unwrap();
    let command = || {
        let mut child = Command::new(env!("CARGO_BIN_EXE_soulsteads-workboard"));
        child
            .arg("--db")
            .arg(root.path().join("board.sqlite3"))
            .arg("--human-auth-dir")
            .arg(&preview_dir)
            .env_remove("WORKBOARD_API_KEY")
            .env_remove("WORKBOARD_ACTIVITY_ADMIN_KEY_SHA256")
            .env_remove("WORKBOARD_DASHBOARD_VIEWER_KEY_SHA256");
        child
    };
    let mut cli = command()
        .args(["accounts", "--as", "admin", "list"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    cli.stdin
        .take()
        .unwrap()
        .write_all(password.as_bytes())
        .unwrap();
    let output = cli.wait_with_output().unwrap();
    assert!(
        !output.status.success(),
        "ordinary account CLI unexpectedly opened preview"
    );
    let diagnostic = String::from_utf8_lossy(&output.stderr).to_string()
        + &String::from_utf8_lossy(&output.stdout);
    assert!(diagnostic.contains("account storage is unavailable or not private"));
    assert!(!diagnostic.contains(password));

    let mut web = command()
        .args([
            "web",
            "--listen",
            "127.0.0.1:0",
            "--human-dev-allow-http-loopback",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(status) = web.try_wait().unwrap() {
            assert!(
                !status.success(),
                "ordinary human web startup unexpectedly accepted preview"
            );
            break;
        }
        if Instant::now() >= deadline {
            let _ = web.kill();
            let _ = web.wait();
            panic!("ordinary human web listener did not reject the preview database");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let output = web.wait_with_output().unwrap();
    let diagnostic = String::from_utf8_lossy(&output.stderr).to_string()
        + &String::from_utf8_lossy(&output.stdout);
    assert!(diagnostic.contains("account storage is unavailable or not private"));
    assert!(!diagnostic.contains("http://127.0.0.1:"));
    assert!(!diagnostic.contains(password));
    assert_eq!(
        std::fs::read(preview_dir.join("accounts.sqlite3")).unwrap(),
        snapshot
    );
}
