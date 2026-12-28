use std::{
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::TempDir;

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_soulsteads-workboard")
}

fn output(dir: &TempDir, args: &[&str]) -> std::process::Output {
    Command::new(binary())
        .args(args)
        .env("XDG_CONFIG_HOME", dir.path().join("config"))
        .env("HOME", dir.path())
        .env_remove("WORKBOARD_DB")
        .output()
        .unwrap()
}

#[test]
fn service_install_dry_run_renders_a_loopback_unit_without_creating_a_database() {
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("state with spaces%${FIXTURE}.sqlite3");
    let database = database.to_str().unwrap();
    let out = output(&dir, &["--db", database, "service", "install", "--dry-run"]);
    assert!(
        out.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let preview = String::from_utf8(out.stdout).unwrap();
    assert!(preview.contains("[Service]\nType=simple\n"));
    assert!(preview.contains("\"web\" \"--listen\" \"127.0.0.1:7878\"\n"));
    assert!(preview.contains("state with spaces%%$${FIXTURE}.sqlite3"));
    assert!(!preview.contains("--private-default-db"));
    assert!(preview.contains("\""));
    assert!(!Path::new(database).exists());
    assert!(!dir.path().join("config").exists());
}

#[test]
fn custom_service_port_is_loopback_only_and_conflicts_with_a_profile() {
    let dir = tempfile::tempdir().unwrap();
    let args = ["service", "install", "--user", "--dry-run", "--port"];
    let with_port = |port| output(&dir, &[&args[..], &[port]].concat());
    for port in ["1024", "8173", "65535"] {
        let out = with_port(port);
        assert!(out.status.success());
        assert!(
            String::from_utf8(out.stdout)
                .unwrap()
                .contains(&format!("\"web\" \"--listen\" \"127.0.0.1:{port}\""))
        );
    }
    for port in ["0", "1", "1023", "65536", "0.0.0.0:8188"] {
        assert!(!with_port(port).status.success());
    }
    let profile = dir.path().join("settings.json");
    std::fs::write(
        &profile,
        r#"{"schema_version":1,"product":"workboard","listen_port":8188}"#,
    )
    .unwrap();
    let conflict = [
        &args[..],
        &["8080", "--web-settings", profile.to_str().unwrap()],
    ]
    .concat();
    assert!(!output(&dir, &conflict).status.success());
    assert!(!dir.path().join(".soulsteads").exists());
    assert!(!dir.path().join("config").exists());
}

#[test]
fn service_install_keeps_a_host_settings_path_and_refuses_invalid_input() {
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("board.sqlite3");
    let settings = dir.path().join("web profile.json");
    let args = [
        "--db",
        database.to_str().unwrap(),
        "service",
        "install",
        "--dry-run",
        "--web-settings",
        settings.to_str().unwrap(),
    ];
    std::fs::write(
        &settings,
        r#"{"schema_version":1,"product":"workboard","listen_port":8188}"#,
    )
    .unwrap();
    let valid = output(&dir, &args);
    assert!(
        valid.status.success(),
        "{}",
        String::from_utf8_lossy(&valid.stdout)
    );
    let unit = String::from_utf8(valid.stdout).unwrap();
    assert!(unit.contains(&format!(
        "\"web\" \"--web-settings\" \"{}\"",
        settings.display()
    )));
    assert!(!unit.contains("--listen"));
    let resolved = output(
        &dir,
        &[
            "--db",
            database.to_str().unwrap(),
            "web",
            "--web-settings",
            settings.to_str().unwrap(),
            "--print-listen",
        ],
    );
    assert!(resolved.status.success());
    assert_eq!(resolved.stdout, b"127.0.0.1:8188\n");
    assert!(!database.exists());

    for bad in [
        r#"{"schema_version":1,"product":"workboard","listen_port":0}"#,
        r#"{"schema_version":1,"product":"skillstore","listen_port":8188}"#,
        r#"{"schema_version":1,"product":"workboard","listen_port":8188,"listen_port":8189}"#,
        r#"{"schema_version":1,"product":"workboard","listen_port":8188,"bind":"0.0.0.0"}"#,
    ] {
        std::fs::write(&settings, bad).unwrap();
        let failed = output(&dir, &args);
        assert!(!failed.status.success());
        let failed = output(
            &dir,
            &[
                "--db",
                database.to_str().unwrap(),
                "web",
                "--web-settings",
                settings.to_str().unwrap(),
            ],
        );
        assert!(!failed.status.success());
        assert!(!database.exists());
    }
}

#[test]
fn service_install_writes_a_new_user_unit_without_touching_the_database() {
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("board.sqlite3");
    let database = database.to_str().unwrap();
    let first = output(&dir, &["--db", database, "service", "install", "--user"]);
    assert!(
        first.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&first.stdout),
        String::from_utf8_lossy(&first.stderr)
    );
    assert!(!Path::new(database).exists());
    let unit = dir
        .path()
        .join("config/systemd/user/soulsteads-workboard.service");
    let bytes = std::fs::read(&unit).unwrap();
    assert!(String::from_utf8_lossy(&bytes).contains("ExecStart="));
    assert!(
        !std::fs::symlink_metadata(&unit)
            .unwrap()
            .file_type()
            .is_symlink()
    );

    let second = output(&dir, &["--db", database, "service", "install", "--user"]);
    assert!(!second.status.success());
    assert_eq!(std::fs::read(&unit).unwrap(), bytes);
}

#[cfg(target_os = "linux")]
#[test]
fn service_install_bounds_unit_mode_and_honors_restrictive_umask() {
    use std::os::unix::fs::MetadataExt;

    for (mask, expected_mode) in [("0000", 0o644), ("0002", 0o644), ("0077", 0o600)] {
        let dir = tempfile::tempdir().unwrap();
        let database = dir.path().join("board.sqlite3");
        // Set the mask in a child only; never alter the parallel test process.
        let out = Command::new("/bin/sh")
            .args([
                "-c",
                "umask \"$1\"; shift; exec \"$@\"",
                "fixture",
                mask,
                binary(),
            ])
            .arg("--db")
            .arg(&database)
            .args(["service", "install", "--user"])
            .env("XDG_CONFIG_HOME", dir.path().join("config"))
            .env("HOME", dir.path())
            .env_remove("WORKBOARD_DB")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stdout)
        );
        let unit = dir
            .path()
            .join("config/systemd/user/soulsteads-workboard.service");
        let metadata = std::fs::symlink_metadata(&unit).unwrap();
        assert!(metadata.is_file());
        assert_eq!(metadata.mode() & 0o777, expected_mode);
        assert_eq!(metadata.uid(), unsafe { libc::geteuid() });
        let parent = std::fs::metadata(unit.parent().unwrap()).unwrap();
        assert_eq!(parent.mode() & 0o777, 0o700);
        assert!(!database.exists());
    }
}

#[cfg(target_os = "linux")]
#[test]
fn service_install_refuses_an_existing_writable_service_directory_without_changing_it() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let parent = dir.path().join("config/systemd/user");
    std::fs::create_dir_all(&parent).unwrap();
    std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o775)).unwrap();
    let database = dir.path().join("workboard.sqlite3");
    let out = output(
        &dir,
        &["--db", database.to_str().unwrap(), "service", "install"],
    );
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("service directory"));
    assert_eq!(
        std::fs::metadata(&parent).unwrap().permissions().mode() & 0o777,
        0o775
    );
    assert!(std::fs::read_dir(parent).unwrap().next().is_none());
}

#[cfg(unix)]
#[test]
fn service_install_refuses_an_existing_unit_symlink() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("board.sqlite3");
    let config = dir.path().join("config/systemd/user");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::set_permissions(&config, std::fs::Permissions::from_mode(0o700)).unwrap();
    let sentinel = dir.path().join("sentinel");
    std::fs::write(&sentinel, b"do not replace").unwrap();
    symlink(&sentinel, config.join("soulsteads-workboard.service")).unwrap();

    let out = output(
        &dir,
        &[
            "--db",
            database.to_str().unwrap(),
            "service",
            "install",
            "--user",
        ],
    );
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("refusing to overwrite"));
    assert_eq!(std::fs::read(sentinel).unwrap(), b"do not replace");
}

#[test]
fn service_install_rejects_relative_databases_and_unsafe_system_requests() {
    let dir = tempfile::tempdir().unwrap();
    let relative = output(
        &dir,
        &["--db", "board.sqlite3", "service", "install", "--dry-run"],
    );
    assert!(!relative.status.success());
    assert!(String::from_utf8_lossy(&relative.stdout).contains("absolute"));

    let database: PathBuf = dir.path().join("board.sqlite3");
    let database = database.to_str().unwrap();
    let missing_account = output(
        &dir,
        &[
            "--db",
            database,
            "service",
            "install",
            "--system",
            "--dry-run",
        ],
    );
    assert!(!missing_account.status.success());
    assert!(String::from_utf8_lossy(&missing_account.stdout).contains("--run-as"));

    let root_account = output(
        &dir,
        &[
            "--db",
            database,
            "service",
            "install",
            "--system",
            "--run-as",
            "root",
            "--dry-run",
        ],
    );
    assert!(!root_account.status.success());
    assert!(String::from_utf8_lossy(&root_account.stdout).contains("non-root"));
}

#[test]
fn version_uses_the_shipped_executable_name() {
    let dir = tempfile::tempdir().unwrap();
    let result = output(&dir, &["--version"]);
    assert!(result.status.success());
    assert!(
        String::from_utf8(result.stdout)
            .unwrap()
            .starts_with("soulsteads-workboard ")
    );
}

#[test]
fn service_preview_defaults_to_private_user_data_without_writing_it() {
    let dir = tempfile::tempdir().unwrap();
    let out = output(&dir, &["service", "install", "--user", "--dry-run"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let preview = String::from_utf8(out.stdout).unwrap();
    assert!(
        preview.contains(
            dir.path()
                .join(".soulsteads/workboard/workboard.sqlite3")
                .to_str()
                .unwrap()
        )
    );
    assert!(preview.contains("--private-default-db"));
    assert!(!dir.path().join(".soulsteads").exists());
    assert!(!dir.path().join("config").exists());
}

#[test]
fn system_preview_defaults_to_system_data_not_etc_or_home() {
    if unsafe { libc::geteuid() } == 0 {
        return;
    }
    let account = unsafe { libc::getpwuid(libc::geteuid()) };
    assert!(!account.is_null());
    let user = unsafe { std::ffi::CStr::from_ptr((*account).pw_name) }
        .to_str()
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let out = output(
        &dir,
        &[
            "service",
            "install",
            "--system",
            "--run-as",
            user,
            "--dry-run",
        ],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let preview = String::from_utf8(out.stdout).unwrap();
    assert!(preview.contains("/var/lib/soulsteads/workboard/workboard.sqlite3"));
    assert!(preview.contains(&format!("User={user}")));
    assert!(!dir.path().join(".soulsteads").exists());
    assert!(!dir.path().join("config").exists());
}

#[test]
fn implicit_user_service_checks_default_path_at_install_and_launch() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::process::Stdio;

    if unsafe { libc::geteuid() } == 0 {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let suite = dir.path().join(".soulsteads");
    let board = suite.join("workboard");
    let database = board.join("workboard.sqlite3");
    let outside = tempfile::tempdir().unwrap();
    let alternate = outside.path().join("workboard.sqlite3");
    assert!(
        output(&dir, &["--db", alternate.to_str().unwrap(), "setup"])
            .status
            .success()
    );
    let original = std::fs::read(&alternate).unwrap();
    symlink(outside.path(), &suite).unwrap();
    let rejected = output(&dir, &["service", "install", "--user"]);
    assert!(!rejected.status.success());
    assert!(!dir.path().join("config").exists());
    assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 1);
    std::fs::remove_file(&suite).unwrap();

    let installed = output(&dir, &["service", "install", "--user"]);
    assert!(
        installed.status.success(),
        "{}",
        String::from_utf8_lossy(&installed.stdout)
    );
    assert!(!suite.exists());
    let unit = std::fs::read_to_string(
        dir.path()
            .join("config/systemd/user/soulsteads-workboard.service"),
    )
    .unwrap();
    let exec = unit
        .lines()
        .find_map(|line| line.strip_prefix("ExecStart="))
        .unwrap();
    let args: Vec<_> = exec.trim_matches('"').split("\" \"").collect();
    assert!(args.contains(&"--private-default-db"));
    assert!(args.contains(&database.to_str().unwrap()));
    let launch = || {
        let mut child = Command::new(binary())
            .args(&args[1..])
            .env("HOME", dir.path())
            // A later service environment must not override the pinned path.
            .env("WORKBOARD_DB", &alternate)
            .env_remove("WORKBOARD_API_KEY")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        for _ in 0..100 {
            if child.try_wait().unwrap().is_some() {
                let out = child.wait_with_output().unwrap();
                assert!(!out.status.success());
                assert!(String::from_utf8_lossy(&out.stdout).contains("default Workboard"));
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        child.kill().unwrap();
        let _ = child.wait();
        panic!("unsafe default service unexpectedly kept running");
    };
    symlink(outside.path(), &suite).unwrap();
    launch();
    std::fs::remove_file(&suite).unwrap();
    std::fs::create_dir(&suite).unwrap();
    std::fs::set_permissions(&suite, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::create_dir(&board).unwrap();
    std::fs::set_permissions(&board, std::fs::Permissions::from_mode(0o700)).unwrap();
    symlink(&alternate, &database).unwrap();
    launch();
    std::fs::remove_file(&database).unwrap();
    std::fs::copy(&alternate, &database).unwrap();
    std::fs::set_permissions(&database, std::fs::Permissions::from_mode(0o644)).unwrap();
    launch();
    assert_eq!(std::fs::read(&database).unwrap(), original);
    assert_eq!(std::fs::read(&alternate).unwrap(), original);
    assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 1);
    let explicit = output(&dir, &["--db", database.to_str().unwrap(), "setup"]);
    assert!(explicit.status.success());
}

#[cfg(target_os = "linux")]
#[test]
fn empty_xdg_config_home_uses_the_default_service_directory() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir(&home).unwrap();
    let run = |config: &str, args: &[&str]| {
        Command::new(binary())
            .arg("--db")
            .arg(home.join("board.sqlite3"))
            .arg("service")
            .args(args)
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", config)
            .current_dir(dir.path())
            .output()
            .unwrap()
    };

    // With no definition, status checks both paths without contacting systemd.
    if !rustix::process::geteuid().is_root() {
        let status = run("", &["status", "--json"]);
        assert!(status.status.success(), "{status:?}");
        let report: serde_json::Value = serde_json::from_slice(&status.stdout).unwrap();
        assert_eq!(report["installed"], false);
    }
    assert!(!run("relative", &["install", "--user"]).status.success());
    let install = run("", &["install", "--user"]);
    assert!(install.status.success(), "{install:?}");
    assert!(
        home.join(".config/systemd/user/soulsteads-workboard.service")
            .is_file()
    );
    assert!(!dir.path().join("systemd").exists());
    assert!(!home.join("board.sqlite3").exists());
}
