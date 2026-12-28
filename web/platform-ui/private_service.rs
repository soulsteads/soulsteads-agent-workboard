//! Linux user service copies. Products supply their fixed command, user unit
//! path and complete renderer. Copying a binary never starts or replaces a
//! service. Control and discovery check the selected copy under the unit lock.
#![forbid(unsafe_code)]

use super::user_service::selected;
use super::user_service::systemd_literal::{absolute_posix_path, systemd_argument};
use rustix::{
    fs::{open, Mode, OFlags},
    process::{geteuid, getuid},
};
use sha2::{Digest, Sha256};
use std::{
    env,
    fs::{self, File, Permissions},
    io::{self, Read, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
};

const LIMIT: usize = 64 * 1024;

fn conflict() -> io::Error {
    io::Error::other(
        "Cannot verify the private service. Check its executable, unit, archive and directory ownership.",
    )
}

fn root(product: &str) -> io::Result<PathBuf> {
    let home = PathBuf::from(env::var_os("HOME").ok_or_else(conflict)?);
    if !home.to_str().is_some_and(absolute_posix_path)
        || !product.starts_with("soulsteads-")
        || !product
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        || getuid().is_root()
        || getuid() != geteuid()
    {
        return Err(conflict());
    }
    Ok(home.join(".soulsteads/services").join(product))
}

// Validate each existing ancestor before creating the next one. Never change
// existing permissions, including on a shared home or XDG configuration tree.
fn directories(directory: &Path, private: bool, create: bool) -> io::Result<()> {
    let home = PathBuf::from(env::var_os("HOME").ok_or_else(conflict)?);
    let uid = geteuid().as_raw();
    let suite = home.join(".soulsteads");
    if !directory.to_str().is_some_and(absolute_posix_path) {
        return Err(conflict());
    }
    for path in directory.ancestors().collect::<Vec<_>>().into_iter().rev() {
        let personal = private && path.starts_with(&suite);
        if create && ((!private && !home.starts_with(path)) || personal) {
            match fs::DirBuilder::new().mode(0o700).create(path) {
                Ok(()) => File::open(path.parent().ok_or_else(conflict)?)?.sync_all()?,
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }
        let meta = fs::symlink_metadata(path)?;
        let sticky = meta.uid() == 0 && meta.mode() & 0o1000 != 0;
        if !meta.is_dir()
            || (meta.uid() != uid
                && (meta.uid() != 0 || personal || path == home || path == directory))
            || (meta.mode() & 0o022 != 0 && !sticky)
            || (personal && path != suite && meta.mode() & 0o077 != 0)
        {
            return Err(conflict());
        }
    }
    Ok(())
}

fn owned(path: &Path, mode: Option<u32>) -> io::Result<File> {
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
    let file = File::from(open(path, flags, Mode::empty())?);
    let meta = file.metadata()?;
    if !meta.is_file()
        || meta.uid() != geteuid().as_raw()
        || meta.nlink() != 1
        || meta.mode() & 0o022 != 0
        || mode.is_some_and(|m| meta.mode() & 0o7777 != m)
    {
        return Err(conflict());
    }
    Ok(file)
}

fn digest(mut file: File) -> io::Result<String> {
    let mut hash = Sha256::new();
    io::copy(&mut file, &mut hash)?;
    Ok(format!("{:x}", hash.finalize()))
}

fn source() -> io::Result<File> {
    let file = File::open("/proc/self/exe")?;
    let meta = file.metadata()?;
    if !meta.is_file()
        || meta.mode() & 0o6022 != 0
        || ![0, geteuid().as_raw()].contains(&meta.uid())
    {
        return Err(conflict());
    }
    Ok(file)
}

/// Compute the destination without writing anything, including in dry runs.
pub fn destination(product: &str) -> io::Result<PathBuf> {
    Ok(root(product)?.join(digest(source()?)?).join(product))
}

fn archive(directory: &Path, unit: &[u8]) -> PathBuf {
    directory.join(format!("{:x}.service", Sha256::digest(unit)))
}

fn read_unit(path: &Path, mode: Option<u32>) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    owned(path, mode)?
        .take(LIMIT as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.is_empty() || bytes.len() > LIMIT || bytes.contains(&0) {
        return Err(conflict());
    }
    Ok(bytes)
}

fn literal(path: &Path) -> io::Result<String> {
    systemd_argument(path.to_str().ok_or_else(conflict)?).map_err(|_| conflict())
}

// An existing unit whose referenced files are gone needs repair. A missing
// archive can also mean the installed unit was edited after publication.
fn required<T>(result: io::Result<T>, message: &'static str) -> io::Result<T> {
    result.map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => io::Error::new(error.kind(), message),
        _ => error,
    })
}

/// The installer and controller agree on the literal form of ExecStart.
/// No path from a definition is passed through to systemd or executed.
fn select(product: &str, target: &Path, unit: &str) -> io::Result<PathBuf> {
    let current = env::current_exe()?;
    let root = root(product)?;
    let quoted = format!("{}/", literal(&root)?.trim_end_matches('"'));
    let prefix = format!("ExecStart={quoted}");
    let Some(rest) = unit.lines().find_map(|line| line.strip_prefix(&prefix)) else {
        // A reformatted or unquoted private command must never be
        // mistaken for an older direct installation.
        let raw = format!("{}/", root.to_str().ok_or_else(conflict)?);
        let reserved = unit.lines().any(|line| {
            let Some((key, value)) = line.trim_start().split_once('=') else {
                return false;
            };
            let command = value.trim_start();
            key.starts_with("Exec") && (command.starts_with(&quoted) || command.starts_with(&raw))
        });
        return if reserved || current.starts_with(root) {
            Err(conflict())
        } else {
            Ok(current)
        };
    };
    let (hash, _) = rest.split_once('/').ok_or_else(conflict)?;
    if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(conflict());
    }
    let directory = root.join(hash);
    let exe = directory.join(product);
    let bytes = unit.as_bytes();
    selected::validate(&format!("{product}.service"), target, &exe, unit)?;
    directories(target.parent().ok_or_else(conflict)?, false, false)?;
    const MISSING_EXE: &str =
        "The private service executable is missing. Restore the verified service copy before retrying.";
    const MISSING_UNIT: &str =
        "The private service unit has no matching archive. Check for edits or restore the original unit and archive.";
    required(directories(&directory, true, false), MISSING_EXE)?;
    let record = required(
        read_unit(&archive(&directory, bytes), Some(0o600)),
        MISSING_UNIT,
    )?;
    if record != bytes || digest(required(owned(&exe, Some(0o700)), MISSING_EXE)?)? != hash {
        return Err(conflict());
    }
    Ok(exe)
}

/// Select the service executable when comparing an existing definition.
/// For direct installs or a missing definition, use the running CLI.
pub fn resolve(product: &str, target: &Path) -> io::Result<PathBuf> {
    selected::inspect(&format!("{product}.service"), target, |unit| {
        select(product, target, unit)
    })?
    .map_or_else(env::current_exe, Ok)
}

/// Manage only this user's fixed product unit. A direct installation still
/// requires the physical caller. Private copies also require the exact archive.
pub fn control(product: &str, target: &Path, action: &str, json: bool) -> io::Result<String> {
    selected::control(
        &format!("{product}.service"),
        target,
        action,
        json,
        |unit| select(product, target, unit),
    )
}

/// Return a local desktop discovery hint. Keep product argument checks.
pub fn installed_arguments(product: &str, target: &Path) -> io::Result<Option<Vec<String>>> {
    selected::arguments(&format!("{product}.service"), target, |unit| {
        select(product, target, unit)
    })
}

/// Read an owner-checked snapshot to look up a product-specific desktop
/// setting. Private units require their exact archive. A legacy file can be
/// partial. Never treat this as authorization, run it or expose its content.
pub fn installed_definition(product: &str, target: &Path) -> io::Result<Option<String>> {
    selected::inspect(&format!("{product}.service"), target, |unit| {
        let executable = select(product, target, unit)?;
        // A settings-only legacy file has no executable to check.
        if unit
            .lines()
            .any(|line| line.trim_start().starts_with("Exec"))
        {
            selected::validate(&format!("{product}.service"), target, &executable, unit)?;
        }
        Ok(unit.to_owned())
    })
}

fn publish(path: &Path, mode: u32, mut data: impl Read) -> io::Result<()> {
    let parent = path.parent().ok_or_else(conflict)?;
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    io::copy(&mut data, &mut temporary)?;
    temporary.flush()?;
    temporary
        .as_file()
        .set_permissions(Permissions::from_mode(mode))?;
    temporary.as_file().sync_all()?;
    temporary.persist_noclobber(path).map_err(|err| err.error)?;
    File::open(parent)?.sync_all()
}

/// Publish the unit last. Exact immutable artifacts can be reused after an
/// interruption or intentional uninstall. No existing unit is ever replaced.
pub fn install(product: &str, target: &Path, unit: &str) -> io::Result<()> {
    let exe = destination(product)?;
    let directory = exe.parent().ok_or_else(conflict)?;
    let parent = target.parent().ok_or_else(conflict)?;
    if unit.is_empty() || unit.len() > LIMIT || unit.contains('\0') {
        return Err(conflict());
    }
    let prefix = format!("ExecStart={} ", literal(&exe)?);
    if !unit.lines().any(|line| line.starts_with(&prefix)) {
        return Err(conflict());
    }
    selected::validate(&format!("{product}.service"), target, &exe, unit)?;
    directories(parent, false, true)?;
    match target.symlink_metadata() {
        Ok(_) => {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "Refusing to overwrite an existing user service.",
            ));
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    directories(directory, true, true)?;
    if !exe.try_exists()? {
        publish(&exe, 0o700, source()?)?;
    }
    if directory.file_name() != Some(std::ffi::OsStr::new(&digest(owned(&exe, Some(0o700))?)?)) {
        return Err(conflict());
    }
    let record = archive(directory, unit.as_bytes());
    if !record.try_exists()? {
        publish(&record, 0o600, unit.as_bytes())?;
    }
    if read_unit(&record, Some(0o600))? != unit.as_bytes() {
        return Err(conflict());
    }
    publish(target, 0o600, unit.as_bytes())
}
