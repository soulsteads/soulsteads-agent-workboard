//! Account stores require protected ancestors, even in tests. A checkout or
//! the system temporary directory may be group-writable.
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::PathBuf;

pub fn private_dir() -> tempfile::TempDir {
    let uid = unsafe { libc::geteuid() };
    let home = std::env::var_os("HOME").map(PathBuf::from);
    std::iter::once(std::env::temp_dir())
        .chain(home)
        .chain(std::env::current_dir())
        .filter_map(|path| path.canonicalize().ok())
        .filter(|path| {
            path.ancestors().all(|dir| {
                dir.metadata().is_ok_and(|info| {
                    info.is_dir()
                        && (info.uid() == uid || info.uid() == 0)
                        && info.mode() & 0o022 == 0
                })
            })
        })
        .find_map(|parent| {
            tempfile::Builder::new()
                .prefix("wb-human-")
                .permissions(std::fs::Permissions::from_mode(0o700))
                .tempdir_in(parent)
                .ok()
        })
        .expect("Set TMPDIR to an owner-controlled directory with protected ancestors")
}
