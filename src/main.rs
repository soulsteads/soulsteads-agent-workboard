mod account_cli;
#[cfg(target_os = "linux")]
mod desktop;
mod desktop_dispatch;
#[cfg(target_os = "linux")]
#[rustfmt::skip]
#[path = "../web/platform-ui/private_service.rs"]
#[allow(dead_code)]
mod private_service;
#[rustfmt::skip]
#[path = "../web/platform-ui/product_app.rs"]
// The reviewed Platform snapshot also includes the legacy launcher. Workboard
// uses only its port discovery on Linux; the native overlay is in-process.
#[allow(dead_code)]
mod product_app;
#[rustfmt::skip]
#[path = "../web/platform-ui/user_service.rs"]
#[allow(dead_code)]
mod user_service;

use agent_workboard::{Command, Store, accounts::Accounts, mcp, web};
use clap::{Parser, Subcommand};
use serde::Deserialize;
use serde_json::json;
use std::{
    ffi::CString,
    fs::{self, OpenOptions},
    io::Write,
    io::{self, Read},
    net::{Ipv4Addr, SocketAddr},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    process::ExitCode,
};

#[derive(Parser)]
#[command(
    name = "soulsteads-workboard",
    version,
    about = "Keep agent work visible and actionable. Issue coordination for agents; JSON on stdout, diagnostics on stderr. See docs/operations.md.",
    after_help = desktop_dispatch::HELP_FOOTER
)]
struct Args {
    /// SQLite board state (default: ~/.soulsteads/workboard/workboard.sqlite3;
    /// system-service installation: /var/lib/soulsteads/workboard/workboard.sqlite3).
    #[arg(long, env = "WORKBOARD_DB", global = true)]
    db: Option<PathBuf>,
    /// Apply the private user-default checks to a pinned absolute default path.
    /// Used by generated user service units and the bootstrap installer.
    #[arg(long, global = true, requires = "db")]
    private_default_db: bool,
    #[arg(long, env = "WORKBOARD_ACTOR", default_value = "agent", global = true)]
    actor: String,
    /// Authenticate as the key's agent (overrides --actor); prefer the env var.
    #[arg(long, env = "WORKBOARD_API_KEY", global = true, hide_env_values = true)]
    api_key: Option<String>,
    /// Owner-private directory for local human accounts (opt-in).
    #[arg(long, global = true)]
    human_auth_dir: Option<PathBuf>,
    #[command(subcommand)]
    mode: Mode,
}
#[derive(Subcommand)]
enum Mode {
    /// Prepare a fresh local board. Use --foreground for first-owner browser setup.
    Setup {
        /// Start an isolated foreground dashboard and open the private owner setup launcher.
        #[arg(long)]
        foreground: bool,
        /// Bind the fresh local dashboard to this port.
        #[arg(long, requires = "foreground")]
        port: Option<u16>,
        /// Create the first owner with a manually entered host code.
        #[arg(long, requires = "foreground")]
        require_setup_code: bool,
    },
    /// Execute one command JSON; omit JSON or pass '-' to read stdin.
    Run {
        json: Option<String>,
        /// Make a retry safe: repeating the same command with the same key returns the
        /// original result (with "replayed":true) instead of applying it twice.
        #[arg(long)]
        idempotency_key: Option<String>,
        /// Omit lease tokens when inspecting or sharing command output.
        #[arg(long, env = "WORKBOARD_REDACT_LEASES")]
        redact_leases: bool,
    },
    /// Print the complete JSON Schema for commands (does not open the database).
    Schema,
    /// Run the MCP JSON-RPC stdio server. Never emits non-protocol stdout.
    Mcp,
    /// Serve the dashboard and authenticated API with role-based access.
    Web {
        /// Listener address (default: 127.0.0.1:7878).
        #[arg(long, conflicts_with = "web_settings")]
        listen: Option<SocketAddr>,
        /// Read loopback listener settings from this JSON file.
        #[arg(long)]
        web_settings: Option<PathBuf>,
        /// Disable browser pages and assets while retaining the authenticated HTTP API.
        #[arg(long)]
        no_web_ui: bool,
        /// Print the resolved address without opening the database or starting a server.
        #[arg(long)]
        print_listen: bool,
        /// Dedicated public HTTPS origin of the local TLS reverse proxy.
        #[arg(long, conflicts_with = "human_dev_allow_http_loopback")]
        human_origin: Option<String>,
        /// Development only: accept human sign-in on plain HTTP loopback.
        #[arg(long)]
        human_dev_allow_http_loopback: bool,
    },
    /// Open native Workboard in a desktop build, or show the browser address.
    App {
        /// Override the desktop preference and the discovered local listener.
        #[arg(long, value_parser = clap::value_parser!(u16).range(1..))]
        port: Option<u16>,
        /// Use a specific private launcher. Fresh local setup is detected automatically.
        #[arg(long)]
        open_setup: Option<PathBuf>,
    },
    /// Manage local human accounts; passwords are read only from piped stdin.
    Accounts(account_cli::Args),
    /// Review and change installation display preferences on the Workboard host.
    Settings(agent_workboard::settings::Args),
    /// Install or control the Workboard dashboard service.
    Service {
        #[command(subcommand)]
        command: ServiceCommand,
    },
}

#[derive(Subcommand)]
enum ServiceCommand {
    /// Write a new service definition without starting it.
    Install(ServiceInstall),
    Start(ServiceControl),
    Stop(ServiceControl),
    Restart(ServiceControl),
    Status(ServiceControl),
    Enable(ServiceControl),
    Disable(ServiceControl),
    /// Remove the service definition and keep the Workboard database and configuration.
    Uninstall {
        #[arg(long)]
        yes: bool,
        #[arg(long)]
        json: bool,
    },
}

#[derive(clap::Args)]
struct ServiceControl {
    /// Print machine-readable lifecycle status.
    #[arg(long)]
    json: bool,
}

impl ServiceCommand {
    fn control(self) -> Result<(), serde_json::Value> {
        let (action, json) = match self {
            Self::Start(options) => ("start", options.json),
            Self::Stop(options) => ("stop", options.json),
            Self::Restart(options) => ("restart", options.json),
            Self::Status(options) => ("status", options.json),
            Self::Enable(options) => ("enable", options.json),
            Self::Disable(options) => ("disable", options.json),
            Self::Uninstall { yes: true, json } => ("uninstall", json),
            Self::Uninstall { .. } => {
                return Err(invalid(
                    "Pass --yes to uninstall the Workboard user service.",
                ));
            }
            Self::Install(_) => unreachable!("service installation is handled separately"),
        };
        let target = user_service_definition()?;
        #[cfg(target_os = "linux")]
        let output = private_service::control(COMMAND, &target, action, json).map_err(io_error)?;
        #[cfg(not(target_os = "linux"))]
        let output = user_service::control(
            UNIT_NAME,
            Some(LAUNCHD_LABEL),
            &target,
            &std::env::current_exe().map_err(io_error)?,
            action,
            json,
        )
        .map_err(io_error)?;
        println!("{}", output.trim_end());
        Ok(())
    }
}

#[derive(clap::Args)]
struct ServiceInstall {
    /// Install into the invoking user's systemd unit directory (the default).
    #[arg(long)]
    user: bool,
    /// Pin a private copy of this executable across Linuxbrew upgrades.
    #[cfg(target_os = "linux")]
    #[arg(long, requires = "user", conflicts_with = "system")]
    private_executable: bool,
    /// Install into /etc/systemd/system; requires --run-as and root privileges.
    #[arg(long)]
    system: bool,
    /// Non-root account used by a system unit. Required with --system.
    #[arg(long)]
    run_as: Option<String>,
    /// Use this absolute listener settings path when the service starts.
    #[arg(long)]
    web_settings: Option<PathBuf>,
    /// Choose a loopback port for the installed service (default: 7878).
    #[arg(long, conflicts_with = "web_settings", value_parser = clap::value_parser!(u16).range(1024..))]
    port: Option<u16>,
    /// Exact HTTPS origin used by a dedicated human-account reverse proxy.
    #[arg(long, conflicts_with = "human_dev_allow_http_loopback")]
    human_origin: Option<String>,
    /// Allow human sign-in at a direct local dashboard.
    #[arg(long)]
    human_dev_allow_http_loopback: bool,
    /// Print the unit instead of writing it.
    #[arg(long)]
    dry_run: bool,
}

#[cfg(target_os = "linux")]
const COMMAND: &str = "soulsteads-workboard";
const UNIT_NAME: &str = "soulsteads-workboard.service";
const LAUNCHD_LABEL: &str = "org.soulsteads.workboard";
const SYSTEM_DATABASE: &str = "/var/lib/soulsteads/workboard/workboard.sqlite3";
const DEFAULT_WEB_LISTEN: SocketAddr =
    SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST), 7878);
const MAX_WEB_SETTINGS_BYTES: u64 = 4096;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WebSettings {
    schema_version: u8,
    product: WebSettingsProduct,
    listen_port: u16,
}

#[derive(Deserialize)]
enum WebSettingsProduct {
    #[serde(rename = "workboard")]
    Workboard,
}

fn read_web_settings(path: &Path) -> Result<SocketAddr, serde_json::Value> {
    let mut contents = Vec::new();
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|_| invalid("cannot open the web settings file"))?;
    if !file.metadata().is_ok_and(|meta| meta.is_file()) {
        return Err(invalid("web settings must be a regular file"));
    }
    file.take(MAX_WEB_SETTINGS_BYTES + 1)
        .read_to_end(&mut contents)
        .map_err(|_| invalid("cannot read the web settings file"))?;
    if contents.len() as u64 > MAX_WEB_SETTINGS_BYTES {
        return Err(invalid("web settings exceed 4096 bytes"));
    }
    let WebSettings {
        schema_version,
        product: WebSettingsProduct::Workboard,
        listen_port,
    } = serde_json::from_slice(&contents).map_err(|_| invalid("invalid Workboard web settings"))?;
    if schema_version != 1 || listen_port < 1024 {
        return Err(invalid(
            "web settings require schema version 1 and a port between 1024 and 65535",
        ));
    }
    Ok(SocketAddr::from((Ipv4Addr::LOCALHOST, listen_port)))
}

fn default_user_database() -> Result<PathBuf, serde_json::Value> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| invalid("HOME is required for the default Workboard database"))?;
    if !home.is_absolute() {
        return Err(invalid("HOME must be an absolute path"));
    }
    Ok(home.join(".soulsteads/workboard/workboard.sqlite3"))
}

// Only the implicit user database creates directories. Explicit paths retain
// their existing semantics. Refuse links, unsafe directories and non-owned
// state; never silently redirect to an older database.
fn prepare_user_database(database: &Path, provision: bool) -> Result<(), serde_json::Value> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    let parent = database
        .parent()
        .ok_or_else(|| invalid("missing database parent"))?;
    let suite = parent
        .parent()
        .ok_or_else(|| invalid("missing Soulsteads directory"))?;
    let home = suite.parent().ok_or_else(|| invalid("missing HOME"))?;
    if !database.is_absolute()
        || database.file_name().and_then(|n| n.to_str()) != Some("workboard.sqlite3")
        || parent.file_name().and_then(|n| n.to_str()) != Some("workboard")
        || suite.file_name().and_then(|n| n.to_str()) != Some(".soulsteads")
    {
        return Err(invalid(
            "private default database must be an absolute .soulsteads/workboard/workboard.sqlite3 path",
        ));
    }
    let uid = unsafe { libc::geteuid() };
    if uid == 0 {
        return Err(invalid(
            "use an explicit --db path for root or system operation",
        ));
    }
    for (directory, create) in [(home, false), (suite, true), (parent, true)] {
        if create && provision {
            match fs::DirBuilder::new().mode(0o700).create(directory) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(io_error(error)),
            }
        }
        let meta = match fs::symlink_metadata(directory) {
            Ok(meta) => meta,
            Err(error) if create && !provision && error.kind() == io::ErrorKind::NotFound => {
                return Ok(());
            }
            Err(error) => return Err(io_error(error)),
        };
        if !meta.file_type().is_dir()
            || meta.uid() != uid
            || meta.mode() & 0o022 != 0
            || (directory != home && meta.mode() & 0o077 != 0)
        {
            return Err(invalid(format!(
                "unsafe default Workboard directory {}",
                directory.display()
            )));
        }
    }
    match fs::symlink_metadata(database) {
        Ok(meta) if meta.file_type().is_file() && meta.uid() == uid && meta.mode() & 0o077 == 0 => {
        }
        Ok(_) => {
            return Err(invalid(
                "default Workboard database must be a private regular file owned by the user",
            ));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(io_error(error)),
    }
    Ok(())
}

fn invalid(message: impl Into<String>) -> serde_json::Value {
    json!({"code":"invalid","message":message.into()})
}

fn io_error(error: impl std::fmt::Display) -> serde_json::Value {
    json!({"code":"io","message":error.to_string()})
}

fn systemd_argument(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len() + 2);
    encoded.push('"');
    for character in value.chars() {
        match character {
            '\\' => encoded.push_str("\\\\"),
            '"' => encoded.push_str("\\\""),
            '\n' => encoded.push_str("\\n"),
            '\r' => encoded.push_str("\\r"),
            '\t' => encoded.push_str("\\t"),
            '%' => encoded.push_str("%%"),
            '$' => encoded.push_str("$$"),
            c if c.is_control() => {
                for byte in c.to_string().bytes() {
                    encoded.push_str(&format!("\\x{byte:02X}"));
                }
            }
            c => encoded.push(c),
        }
    }
    encoded.push('"');
    encoded
}

fn user_unit_directory() -> Result<PathBuf, serde_json::Value> {
    if let Some(config) = std::env::var_os("XDG_CONFIG_HOME").filter(|value| !value.is_empty()) {
        let config = PathBuf::from(config);
        if !config.is_absolute() {
            return Err(invalid("XDG_CONFIG_HOME must be an absolute path"));
        }
        return Ok(config.join("systemd/user"));
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| invalid("HOME is required when XDG_CONFIG_HOME is unset"))?;
    if !home.is_absolute() {
        return Err(invalid("HOME must be an absolute path"));
    }
    Ok(home.join(".config/systemd/user"))
}

fn user_service_definition() -> Result<PathBuf, serde_json::Value> {
    if cfg!(target_os = "macos") {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .ok_or_else(|| invalid("HOME must be an absolute path for a LaunchAgent."))?;
        Ok(home
            .join("Library/LaunchAgents")
            .join(format!("{LAUNCHD_LABEL}.plist")))
    } else {
        Ok(user_unit_directory()?.join(UNIT_NAME))
    }
}

fn validated_system_account(name: &str) -> Result<(), serde_json::Value> {
    if name.is_empty()
        || !(name.as_bytes()[0].is_ascii_alphabetic() || name.starts_with('_'))
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return Err(invalid("--run-as must name an existing local account"));
    }
    let name = CString::new(name).map_err(|_| invalid("--run-as must not contain NUL"))?;
    // getpwnam is only used to validate a requested local account before its name is
    // placed in the unit. The returned record is read immediately and not retained.
    let record = unsafe { libc::getpwnam(name.as_ptr()) };
    if record.is_null() {
        return Err(invalid("--run-as must name an existing local account"));
    }
    let uid = unsafe { (*record).pw_uid };
    if uid == 0 {
        return Err(invalid("--run-as must name a non-root account"));
    }
    Ok(())
}

struct HumanService<'a> {
    accounts: Option<&'a Path>,
    origin: Option<&'a str>,
    direct_local: bool,
}

fn rendered_unit(arguments: &[String], system_user: Option<&str>) -> String {
    let mut unit = String::from(
        "[Unit]\nDescription=Soulsteads Workboard dashboard\nAfter=network.target\n\n[Service]\nType=simple\n",
    );
    if let Some(user) = system_user {
        unit.push_str("User=");
        unit.push_str(user);
        unit.push('\n');
    }
    unit.push_str("UMask=0077\nRestart=on-failure\nRestartSec=5s\nExecStart=");
    for argument in arguments {
        unit.push_str(&systemd_argument(argument));
        unit.push(' ');
    }
    unit.pop();
    unit.push_str("\n\n[Install]\nWantedBy=");
    unit.push_str(if system_user.is_some() {
        "multi-user.target"
    } else {
        "default.target"
    });
    unit.push('\n');
    unit
}

fn service_arguments(
    executable: &Path,
    database: &Path,
    actor: &str,
    private_default: bool,
    web_settings: Option<&Path>,
    port: Option<u16>,
    human: HumanService<'_>,
) -> Result<Vec<String>, serde_json::Value> {
    let executable = executable
        .to_str()
        .ok_or_else(|| invalid("Executable path must be valid UTF-8."))?;
    let database = database
        .to_str()
        .ok_or_else(|| invalid("Service database path must be valid UTF-8."))?;
    let mut arguments = vec![executable.to_string(), "--db".into(), database.into()];
    if private_default {
        arguments.push("--private-default-db".into());
    }
    if let Some(accounts) = human.accounts {
        let path = accounts
            .to_str()
            .ok_or_else(|| invalid("Human account path must be valid UTF-8."))?;
        arguments.extend(["--human-auth-dir".into(), path.into()]);
    }
    arguments.extend(["--actor".into(), actor.into(), "web".into()]);
    if let Some(settings) = web_settings {
        let path = settings
            .to_str()
            .ok_or_else(|| invalid("Web settings path must be valid UTF-8."))?;
        arguments.extend(["--web-settings".into(), path.into()]);
    } else {
        let listen = SocketAddr::from((
            Ipv4Addr::LOCALHOST,
            port.unwrap_or(DEFAULT_WEB_LISTEN.port()),
        ));
        arguments.extend(["--listen".into(), listen.to_string()]);
    }
    if let Some(origin) = human.origin {
        arguments.extend(["--human-origin".into(), origin.into()]);
    } else if human.direct_local {
        arguments.push("--human-dev-allow-http-loopback".into());
    }
    Ok(arguments)
}

fn rendered_launch_agent(arguments: &[String]) -> Result<String, serde_json::Value> {
    let mut plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Label</key><string>{LAUNCHD_LABEL}</string>
<key>ProgramArguments</key><array>
"#
    );
    for argument in arguments {
        if argument.chars().any(char::is_control) {
            return Err(invalid(
                "A LaunchAgent argument contains a control character.",
            ));
        }
        plist.push_str("<string>");
        plist.push_str(
            &argument
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;"),
        );
        plist.push_str("</string>\n");
    }
    plist.push_str("</array>\n<key>Umask</key><integer>63</integer>\n<key>RunAtLoad</key><true/>\n<key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>\n</dict></plist>\n");
    Ok(plist)
}

fn write_new_unit(path: &Path, unit: &str) -> Result<(), serde_json::Value> {
    use std::os::unix::fs::OpenOptionsExt;

    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o644)
        .open(path)
        .map_err(|error| {
            if error.kind() == io::ErrorKind::AlreadyExists {
                invalid(format!(
                    "refusing to overwrite existing unit {}",
                    path.display()
                ))
            } else {
                io_error(error)
            }
        })?;
    file.write_all(unit.as_bytes()).map_err(io_error)?;
    file.sync_all().map_err(io_error)
}

fn install_service(
    database: &Path,
    private_default: bool,
    actor: &str,
    human_accounts: Option<&Path>,
    options: ServiceInstall,
) -> Result<(), serde_json::Value> {
    let ServiceInstall {
        user,
        #[cfg(target_os = "linux")]
        private_executable,
        system,
        run_as,
        web_settings,
        port,
        human_origin,
        human_dev_allow_http_loopback,
        dry_run,
    } = options;
    if user && system {
        return Err(invalid("choose at most one of --user and --system"));
    }
    if system && cfg!(target_os = "macos") {
        return Err(invalid(
            "System Workboard installation uses systemd. Install a user LaunchAgent on macOS.",
        ));
    }
    if human_accounts.is_some_and(|path| !path.is_absolute())
        || (human_origin.is_some() || human_dev_allow_http_loopback) && human_accounts.is_none()
        || human_accounts.is_some() && human_origin.is_none() && !human_dev_allow_http_loopback
    {
        return Err(invalid(
            "Human service setup requires an absolute --human-auth-dir and either --human-origin or --human-dev-allow-http-loopback.",
        ));
    }
    if !database.is_absolute() {
        return Err(invalid("service install requires an absolute --db path"));
    }
    if let Some(settings) = &web_settings {
        if !settings.is_absolute() {
            return Err(invalid(
                "service install requires an absolute --web-settings path",
            ));
        }
        read_web_settings(settings)?;
    }
    let executable = std::env::current_exe().map_err(io_error)?;
    if !executable.is_absolute() {
        return Err(io_error("current executable path is not absolute"));
    }
    let (target, system_user) = if system {
        let account = run_as
            .as_deref()
            .ok_or_else(|| invalid("--system requires --run-as USER"))?;
        validated_system_account(account)?;
        if !dry_run && unsafe { libc::geteuid() } != 0 {
            return Err(invalid("--system installation requires root privileges"));
        }
        (
            PathBuf::from("/etc/systemd/system").join(UNIT_NAME),
            Some(account),
        )
    } else {
        if run_as.is_some() {
            return Err(invalid("--run-as is only valid with --system"));
        }
        (user_service_definition()?, None)
    };
    if system && private_default {
        return Err(invalid(
            "private default database is only for a user service",
        ));
    }
    if private_default && !dry_run {
        // Validate without provisioning: the service will create missing private
        // directories only when it actually starts.
        prepare_user_database(database, false)?;
    }
    #[cfg(target_os = "linux")]
    let executable = if private_executable {
        private_service::destination(COMMAND).map_err(io_error)?
    } else if !system && dry_run {
        private_service::resolve(COMMAND, &target).map_err(io_error)?
    } else {
        executable
    };
    let arguments = service_arguments(
        &executable,
        database,
        actor,
        private_default,
        web_settings.as_deref(),
        port,
        HumanService {
            accounts: human_accounts,
            origin: human_origin.as_deref(),
            direct_local: human_dev_allow_http_loopback,
        },
    )?;
    let unit = if cfg!(target_os = "macos") {
        rendered_launch_agent(&arguments)?
    } else {
        rendered_unit(&arguments, system_user)
    };
    if dry_run {
        print!("{unit}");
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    if private_executable {
        private_service::install(COMMAND, &target, &unit).map_err(io_error)?;
        println!("installed {}", target.display());
        return Ok(());
    }
    if !system {
        user_service::prepare_directory(
            target
                .parent()
                .expect("a service definition always has a parent"),
        )
        .map_err(io_error)?;
    }
    write_new_unit(&target, &unit)?;
    println!("installed {}", target.display());
    Ok(())
}
fn setup(
    database: &Path,
    api_key: Option<&str>,
    foreground: bool,
) -> Result<bool, serde_json::Value> {
    if api_key.is_some() {
        return Err(invalid(
            "Setup is a local operator command; unset WORKBOARD_API_KEY and omit --api-key",
        ));
    }
    // Stage in the same directory, then install without replacing anything.
    // A failing or concurrent setup must never leave a partial board at the target.
    let parent = database
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let existing = || {
        println!(
            "{}",
            json!({"ok":true,"created":false,"database":database,
        "message":"Path already exists; setup made no changes and did not issue a key."})
        )
    };
    match fs::symlink_metadata(database) {
        Ok(metadata) if metadata.file_type().is_file() => {
            existing();
            return Ok(false);
        }
        Ok(_) => {
            return Err(invalid(
                "Setup requires a regular database path, not a directory or symlink",
            ));
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(io_error(e)),
    }
    let staging = tempfile::Builder::new()
        .prefix(".workboard-setup-")
        .tempdir_in(parent)
        .map_err(io_error)?;
    let staged = tempfile::NamedTempFile::new_in(staging.path()).map_err(io_error)?;
    let mut store = Store::open(staged.path()).map_err(|e| e.json())?;
    let mut apply = |value| {
        let command: Command = serde_json::from_value(value).map_err(io_error)?;
        store.execute("local-owner", command).map_err(|e| e.json())
    };
    apply(json!({"op":"agent_register","id":"local-owner","name":"Local owner"}))?;
    apply(json!({"op":"project_create","key":"LOCAL","name":"Local workboard"}))?;
    let key =
        apply(json!({"op":"api_key_create","agent":"local-owner","label":"Local browser setup"}))?;
    drop(store);
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut sidecar = staged.path().as_os_str().to_os_string();
        sidecar.push(suffix);
        match fs::symlink_metadata(sidecar) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(io_error(e)),
            Ok(_) => {
                return Err(io_error(
                    "SQLite setup did not close cleanly; database not installed",
                ));
            }
        }
    }
    match staged.persist_noclobber(database) {
        Ok(_) => {}
        Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => {
            if fs::symlink_metadata(database).is_ok_and(|m| m.file_type().is_file()) {
                existing();
                return Ok(false);
            }
            return Err(invalid(
                "Setup refused to replace an existing non-regular path",
            ));
        }
        Err(e) => return Err(io_error(e.error)),
    }
    let message = if foreground {
        "Save this private key for the issue board and agent access. Continue in the browser to create your local owner account."
    } else {
        "Save the browser key privately; it is shown only once. Start the web command separately."
    };
    println!(
        "{}",
        json!({"ok":true,"created":true,"database":database,"project":"LOCAL",
        "api_key":key["api_key"],"message":message})
    );
    Ok(true)
}

fn setup_foreground(
    database: &Path,
    accounts_dir: Option<&Path>,
    port: u16,
    require_setup_code: bool,
) -> Result<(), serde_json::Value> {
    use std::io::IsTerminal;
    if rustix::process::geteuid().is_root() {
        return Err(invalid(
            "Foreground setup is for a private user-owned Workboard.",
        ));
    }
    if [
        "WORKBOARD_MANAGER_SOCKET",
        "WORKBOARD_DASHBOARD_VIEWER_KEY_SHA256",
        "WORKBOARD_ACTIVITY_ADMIN_KEY_SHA256",
    ]
    .iter()
    .any(|key| std::env::var_os(key).is_some())
    {
        return Err(invalid(
            "Use the existing Workboard web service for a managed installation.",
        ));
    }
    let require_setup_code = require_setup_code
        || ["SSH_CONNECTION", "SSH_CLIENT", "SSH_TTY"]
            .iter()
            .any(|key| std::env::var_os(key).is_some());
    if require_setup_code && !io::stderr().is_terminal() {
        return Err(invalid(
            "Manual owner setup requires a private interactive terminal for the enrollment code.",
        ));
    }
    let database = std::path::absolute(database).map_err(io_error)?;
    let parent = database
        .parent()
        .ok_or_else(|| invalid("Missing Workboard database directory."))?;
    let default_accounts = parent.join("humans");
    let accounts_dir = accounts_dir.unwrap_or(&default_accounts);
    if accounts_dir == database {
        return Err(invalid(
            "Choose a separate directory for local accounts and a file for the board database.",
        ));
    }
    for path in [&*database, accounts_dir] {
        match fs::symlink_metadata(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Ok(_) => {
                return Err(invalid(
                    "Foreground setup needs a new database and new human account directory. Use the existing Workboard service to sign in.",
                ));
            }
            Err(error) => return Err(io_error(error)),
        }
    }
    if !accounts_dir.is_absolute() || (port != 0 && port < 1024) {
        return Err(invalid(
            "Choose an absolute account directory and a local port of at least 1024.",
        ));
    }
    let runtime = tokio::runtime::Runtime::new().map_err(io_error)?;
    runtime.block_on(async {
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let listener = tokio::net::TcpListener::bind(address)
            .await
            .map_err(io_error)?;
        Accounts::create_private_directory(accounts_dir).map_err(|_| {
            invalid("Choose a new account directory under an existing owner-controlled folder. Use an absolute path without symlinks or group-writable directories.")
        })?;
        // Only remove our empty reservation on failure. Never remove an
        // existing directory, account files or another setup's database.
        match setup(&database, None, true) {
            Ok(true) => {}
            result => {
                let _ = fs::remove_dir(accounts_dir);
                result?;
                return Err(invalid(
                    "Another setup already created this Workboard. Open the existing installation.",
                ));
            }
        }
        #[cfg(target_os = "linux")]
        let _desktop_hint = desktop::foreground_hint(
            accounts_dir,
            listener.local_addr().map_err(io_error)?.port(),
        )
        .ok();
        let store = Store::open(&database).map_err(|error| error.json())?;
        web::serve_fresh_local(
            store,
            listener,
            accounts_dir,
            agent_workboard::settings::Installation::new(&database).ok(),
            require_setup_code,
        )
        .await
        .map_err(io_error)
    })
}

fn main() -> ExitCode {
    let args = Args::parse();
    match run(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            println!("{}", json!({"ok":false,"error":e}));
            ExitCode::FAILURE
        }
    }
}
fn run(mut args: Args) -> Result<(), serde_json::Value> {
    // Clap's subcommand validation cannot see a global flag passed before `web`.
    if let Mode::Web {
        human_origin,
        human_dev_allow_http_loopback,
        ..
    } = &args.mode
        && args.human_auth_dir.is_none()
        && (human_origin.is_some() || *human_dev_allow_http_loopback)
    {
        return Err(
            json!({"code":"invalid_input","message":"Human browser options require --human-auth-dir"}),
        );
    }
    if matches!(args.mode, Mode::Schema) {
        println!("{}", mcp::command_schema());
        return Ok(());
    }
    if let Mode::App { port, open_setup } = args.mode {
        #[cfg(target_os = "linux")]
        return desktop::open(
            port,
            open_setup.as_deref(),
            args.human_auth_dir.as_deref(),
            args.db.as_deref(),
        );
        #[cfg(not(target_os = "linux"))]
        return product_app::launch("workboard", port, open_setup.as_deref()).map_err(io_error);
    }
    if let Mode::Service { command } = args.mode {
        return match command {
            ServiceCommand::Install(options) => {
                let private_default =
                    args.private_default_db || (args.db.is_none() && !options.system);
                let database = match args.db {
                    Some(path) => path,
                    None if options.system => PathBuf::from(SYSTEM_DATABASE),
                    None => default_user_database()?,
                };
                install_service(
                    &database,
                    private_default,
                    &args.actor,
                    args.human_auth_dir.as_deref(),
                    options,
                )
            }
            action => action.control(),
        };
    }
    if let Mode::Web {
        listen,
        web_settings,
        print_listen,
        ..
    } = &mut args.mode
    {
        if let Some(settings) = web_settings {
            *listen = Some(read_web_settings(settings)?);
        }
        if *print_listen {
            println!("{}", listen.unwrap_or(DEFAULT_WEB_LISTEN));
            return Ok(());
        }
    }
    if let Mode::Accounts(command) = args.mode {
        return command.run(args.human_auth_dir.as_deref(), args.api_key.is_some());
    }
    let private_default = args.private_default_db || args.db.is_none();
    let database = match args.db {
        Some(path) => path,
        None => default_user_database().map_err(|error| {
            if matches!(args.mode, Mode::Mcp) {
                eprintln!("{error}");
                std::process::exit(1);
            }
            error
        })?,
    };
    if let Mode::Settings(settings) = args.mode {
        if args.api_key.is_some() {
            return Err(invalid(
                "Settings require the local Workboard host owner. Unset WORKBOARD_API_KEY and omit --api-key.",
            ));
        }
        return tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(io_error)?
            .block_on(agent_workboard::settings::cli(&database, settings))
            .map_err(io_error);
    }
    if private_default {
        if matches!(args.mode, Mode::Setup { .. }) && args.api_key.is_some() {
            return setup(&database, args.api_key.as_deref(), false).map(|_| ());
        }
        prepare_user_database(&database, true).map_err(|error| {
            if matches!(args.mode, Mode::Mcp) {
                eprintln!("{error}");
                std::process::exit(1);
            }
            error
        })?;
        // SQLite may create the board and journal files with process umask.
        // The default data location is always private, including new files.
        unsafe { libc::umask(0o077) };
    }
    if let Mode::Setup {
        foreground,
        port,
        require_setup_code,
    } = args.mode
    {
        if !foreground || args.api_key.is_some() {
            return setup(&database, args.api_key.as_deref(), false).map(|_| ());
        }
        return setup_foreground(
            &database,
            args.human_auth_dir.as_deref(),
            port.unwrap_or(DEFAULT_WEB_LISTEN.port()),
            require_setup_code,
        );
    }
    let mut store = match Store::open(&database) {
        Ok(store) => store,
        Err(e) => {
            if matches!(args.mode, Mode::Mcp) {
                eprintln!("{e}");
                std::process::exit(1);
            }
            return Err(e.json());
        }
    };
    if std::env::var("WORKBOARD_ENABLE_PRIVATE_PROJECTS").as_deref() == Ok("1") {
        store = store.allow_private_project_creation();
    }
    if let Some(key) = args
        .api_key
        .as_deref()
        .filter(|_| !matches!(args.mode, Mode::Web { .. }))
    {
        match store.authenticate(key) {
            Ok(Some(agent)) => args.actor = agent.id,
            _ => {
                let error = json!({"code":"unauthorized","message":"Valid API key for an active agent required"});
                if matches!(args.mode, Mode::Mcp) {
                    eprintln!("{error}");
                    std::process::exit(1);
                }
                return Err(error);
            }
        }
    }
    match args.mode {
        Mode::Run {
            json: input,
            idempotency_key,
            redact_leases,
        } => {
            let input = match input {
                Some(s) if s != "-" => s,
                _ => {
                    let mut s = String::new();
                    io::stdin()
                        .take(8 * 1024 * 1024 + 1)
                        .read_to_string(&mut s)
                        .map_err(|e| json!({"code":"io","message":e.to_string()}))?;
                    if s.len() > 8 * 1024 * 1024 {
                        return Err(json!({"code":"invalid","message":"command exceeds 8 MiB"}));
                    }
                    s
                }
            };
            let command: Command = serde_json::from_str(&input)
                .map_err(|e| json!({"code":"invalid","message":e.to_string()}))?;
            if args.api_key.is_some() && command.is_operator_only() {
                return Err(
                    json!({"code":"forbidden","message":"Key and webhook administration requires local operator mode without an API key"}),
                );
            }
            let (mut result, replayed) = match args.api_key.as_deref() {
                Some(token) => {
                    store.execute_with_api_key(token, idempotency_key.as_deref(), command)
                }
                None => store.execute_idempotent(&args.actor, idempotency_key.as_deref(), command),
            }
            .map_err(|e| e.json())?;
            if redact_leases {
                agent_workboard::redact_leases(&mut result);
            }
            if replayed {
                println!("{}", json!({"ok":true,"result":result,"replayed":true}));
            } else {
                println!("{}", json!({"ok":true,"result":result}));
            }
        }
        Mode::Mcp => {
            if let Err(e) = mcp::serve(
                io::stdin().lock(),
                io::stdout().lock(),
                mcp::Server::new(store, args.actor).with_api_key(args.api_key),
            ) {
                eprintln!("MCP transport: {e}");
                std::process::exit(1);
            }
        }
        Mode::Web {
            listen,
            web_settings,
            print_listen: _,
            no_web_ui,
            human_origin,
            human_dev_allow_http_loopback,
        } => {
            let runtime = tokio::runtime::Runtime::new()
                .map_err(|e| json!({"code":"io","message":e.to_string()}))?;
            let human = args
                .human_auth_dir
                .as_deref()
                .map(Accounts::open)
                .transpose()
                .map_err(io_error)?;
            let web_ui = if no_web_ui {
                false
            } else {
                match std::env::var("SOULSTEADS_WEB_UI").as_deref() {
                    Ok("true" | "1") | Err(std::env::VarError::NotPresent) => true,
                    Ok("false" | "0") => false,
                    _ => {
                        return Err(
                            json!({"code":"invalid_input","message":"SOULSTEADS_WEB_UI must be true, false, 1, or 0"}),
                        );
                    }
                }
            };
            runtime
                .block_on(web::serve_with_settings_ui(
                    store,
                    listen.unwrap_or(DEFAULT_WEB_LISTEN),
                    human,
                    human_origin,
                    human_dev_allow_http_loopback,
                    (
                        agent_workboard::settings::Installation::new(&database).ok(),
                        web_settings.is_some(),
                    ),
                    web_ui,
                ))
                .map_err(|e| json!({"code":"io","message":e.to_string()}))?;
        }
        Mode::Schema
        | Mode::Setup { .. }
        | Mode::Service { .. }
        | Mode::App { .. }
        | Mode::Accounts(_)
        | Mode::Settings(_) => unreachable!(),
    }
    Ok(())
}
