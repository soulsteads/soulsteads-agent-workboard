#![cfg(target_os = "linux")]

#[path = "../src/test_support.rs"]
mod test_support;

use std::{
    fs,
    io::{BufRead, BufReader},
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc,
    time::Duration,
};

fn fixture() -> tempfile::TempDir {
    let home = test_support::private_dir();
    let bin = home.path().join(".soulsteads/bin");
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&bin)
        .unwrap();
    let app = bin.join("soulsteads-workboard-desktop");
    fs::write(
        &app,
        "#!/bin/sh\ntouch \"$HOME/legacy-app-executed\"\nexit 99\n",
    )
    .unwrap();
    fs::set_permissions(app, fs::Permissions::from_mode(0o700)).unwrap();
    home
}

fn cli(home: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_soulsteads-workboard"));
    cmd.env_clear()
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .current_dir(home);
    cmd
}

fn app(home: &Path, args: &[&str]) -> String {
    let result = cli(home)
        .env("DISPLAY", ":99")
        .arg("app")
        .args(args)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stdout)
    );
    assert!(!home.join("legacy-app-executed").exists());
    String::from_utf8(result.stdout).unwrap()
}

#[test]
fn installed_ports_respect_direct_overrides_and_product_specific_settings() {
    if rustix::process::geteuid().is_root() {
        return;
    }
    for profile in [false, true] {
        let root = fixture();
        let home = root.path();
        let settings = home.join("profile $test 15%.json");
        let mut cmd = cli(home);
        cmd.args(["service", "install"]);
        if profile {
            fs::write(
                &settings,
                r#"{"schema_version":1,"product":"workboard","listen_port":8411}"#,
            )
            .unwrap();
            cmd.arg("--web-settings").arg(&settings);
        } else {
            cmd.args(["--port", "8411"]);
        }
        assert!(cmd.output().unwrap().status.success());
        assert_eq!(
            app(home, &[]),
            "Open http://127.0.0.1:8411/ in your browser.\n"
        );
        let legacy = home.join("config/soulsteads/desktop/workboard.port");
        fs::create_dir_all(legacy.parent().unwrap()).unwrap();
        fs::write(&legacy, "8414\n").unwrap();
        assert_eq!(
            app(home, &[]),
            "Open http://127.0.0.1:8411/ in your browser.\n"
        );
        let unit = home.join("config/systemd/user/soulsteads-workboard.service");
        let content = fs::read_to_string(&unit).unwrap();
        fs::write(
            &unit,
            content.replace("\"web\"", "\"web\" \"--print-listen\""),
        )
        .unwrap();
        let refused = cli(home).env("DISPLAY", ":99").arg("app").output().unwrap();
        assert!(!refused.status.success());
        assert!(String::from_utf8_lossy(&refused.stdout).contains("app --port"));
        let desktop = home.join(".soulsteads/workboard");
        fs::create_dir_all(&desktop).unwrap();
        fs::write(desktop.join("desktop.port"), "8412\n").unwrap();
        assert_eq!(
            app(home, &[]),
            "Open http://127.0.0.1:8412/ in your browser.\n"
        );
        assert_eq!(
            app(home, &["--port", "8413"]),
            "Open http://127.0.0.1:8413/ in your browser.\n"
        );
    }
}

struct Foreground(Child);
impl Drop for Foreground {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn foreground_launcher_is_bound_to_an_active_local_port() {
    if rustix::process::geteuid().is_root() {
        return;
    }
    let root = fixture();
    let home = root.path();
    let mut child = Foreground(
        cli(home)
            .args(["setup", "--foreground", "--port", "0"])
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let reader = BufReader::new(child.0.stderr.take().unwrap());
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in reader.lines().map_while(Result::ok) {
            if line.contains("Agent Workboard") {
                let _ = tx.send(());
                break;
            }
        }
    });
    rx.recv_timeout(Duration::from_secs(15)).unwrap();
    let dir = home.join(".soulsteads/workboard/humans");
    let path = dir.join("open-setup.html");
    let port = fs::read_to_string(dir.join("foreground.port")).unwrap();
    assert_eq!(
        app(home, &[]),
        format!(
            "Open http://127.0.0.1:{port}/ in your browser.\nOpen the private owner setup launcher locally: {}\n",
            path.display()
        )
    );
    let other = if port == "8422" { "8423" } else { "8422" };
    assert_eq!(
        app(home, &["--port", other]),
        format!("Open http://127.0.0.1:{other}/ in your browser.\n")
    );
    let mismatch = cli(home)
        .env("DISPLAY", ":99")
        .args(["app", "--port", other, "--open-setup"])
        .arg(&path)
        .output()
        .unwrap();
    assert!(!mismatch.status.success());
    assert!(path.is_file());
    drop(child);
    assert_eq!(
        app(home, &[]),
        "Open http://127.0.0.1:7878/ in your browser.\n"
    );
    assert!(path.is_file());
}
