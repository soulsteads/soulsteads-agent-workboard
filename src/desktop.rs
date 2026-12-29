//! Discover one local Workboard listener without starting a service or opening
//! a board database. The desktop verifies the product again before navigation.
use super::{
    Args, DEFAULT_WEB_LISTEN, HumanService, Mode, default_user_database, invalid, io_error,
    product_app, read_web_settings, service_arguments, web,
};
use clap::Parser;
use serde_json::Value;
use std::{
    fs::OpenOptions,
    io::{self, Read, Write},
    net::Ipv4Addr,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};

const HINT: &str = "foreground.port";

// The launcher is consumed when the owner opens the form. Keep the foreground
// port discoverable through sign-in and subsequent app launches. A killed
// process releases the lock, so a leftover hint never selects a stale port.
pub(super) fn foreground_hint(directory: &Path, port: u16) -> io::Result<tempfile::NamedTempFile> {
    let mut file = tempfile::Builder::new()
        .prefix(HINT)
        .rand_bytes(0)
        .tempfile_in(directory)?;
    file.as_file().try_lock()?;
    write!(file, "{port}")?;
    file.flush()?;
    Ok(file)
}

fn foreground_port(directory: &Path) -> Option<u16> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(directory.join(HINT))
        .ok()?;
    let info = file.metadata().ok()?;
    if !info.is_file()
        || info.uid() != rustix::process::geteuid().as_raw()
        || info.nlink() != 1
        || info.mode() & 0o077 != 0
        || info.len() > 5
        || !matches!(file.try_lock(), Err(std::fs::TryLockError::WouldBlock))
    {
        return None;
    }
    let mut text = String::new();
    file.take(6).read_to_string(&mut text).ok()?;
    text.parse::<u16>().ok().filter(|port| *port >= 1024)
}

fn service_port() -> Result<Option<u16>, Value> {
    let unavailable = || {
        invalid(
            "Could not verify the installed Workboard listener. Check service status or use app --port PORT.",
        )
    };
    let executable = std::env::current_exe().map_err(io_error)?;
    let Some(arguments) = super::private_service::installed_arguments(
        super::COMMAND,
        &super::user_service_definition()?,
    )
    .map_err(|_| unavailable())?
    else {
        return Ok(None);
    };
    // Use the normal CLI schema, then require an exact installer round-trip.
    let args = Args::try_parse_from(
        std::iter::once("soulsteads-workboard").chain(arguments.iter().map(String::as_str)),
    )
    .map_err(|_| unavailable())?;
    let Mode::Web {
        listen,
        web_settings,
        print_listen: false,
        no_web_ui: false,
        human_origin,
        human_dev_allow_http_loopback,
    } = args.mode
    else {
        return Err(unavailable());
    };
    let database = args
        .db
        .as_deref()
        .filter(|path| path.is_absolute())
        .ok_or_else(unavailable)?;
    let expected = service_arguments(
        &executable,
        database,
        &args.actor,
        args.private_default_db,
        web_settings.as_deref(),
        listen.map(|address| address.port()),
        HumanService {
            accounts: args.human_auth_dir.as_deref(),
            origin: human_origin.as_deref(),
            direct_local: human_dev_allow_http_loopback,
        },
    )?;
    if arguments != expected[1..] {
        return Err(unavailable());
    }
    match (listen, web_settings) {
        (Some(address), None) if address.ip() == Ipv4Addr::LOCALHOST && address.port() >= 1024 => {
            Ok(Some(address.port()))
        }
        (None, Some(path)) if path.is_absolute() => Ok(Some(read_web_settings(&path)?.port())),
        _ => Err(unavailable()),
    }
}

pub(super) fn open(
    explicit: Option<u16>,
    setup: Option<&Path>,
    accounts: Option<&Path>,
    database: Option<&Path>,
) -> Result<(), Value> {
    let requested = product_app::preferred_port("workboard", explicit).map_err(io_error)?;
    let directory = match setup.and_then(Path::parent).or(accounts) {
        Some(path) => path.to_path_buf(),
        None => {
            let database = match database {
                Some(path) => std::path::absolute(path).map_err(io_error)?,
                None => default_user_database()?,
            };
            database.with_file_name("humans")
        }
    };
    let foreground = foreground_port(&directory);
    let pending = (foreground.is_some() || setup.is_some())
        .then(|| web::pending_owner_launcher(&directory))
        .flatten()
        .filter(|(port, path)| {
            requested.is_none_or(|p| p == *port)
                && setup.is_none_or(|p| p == path)
                && (foreground == Some(*port)
                    || (setup.is_some() && !directory.join(HINT).exists()))
        });
    if setup.is_some() && pending.is_none() {
        return Err(invalid(
            "Check the private Workboard setup file and port. It may have expired or already been opened.",
        ));
    }
    let port = match requested
        .or_else(|| pending.as_ref().map(|(port, _)| *port))
        .or(foreground)
    {
        Some(port) => port,
        None => service_port()?.unwrap_or(DEFAULT_WEB_LISTEN.port()),
    };
    product_app::launch(
        "workboard",
        Some(port),
        pending.as_ref().map(|(_, path)| path.as_path()),
    )
    .map_err(io_error)
}
