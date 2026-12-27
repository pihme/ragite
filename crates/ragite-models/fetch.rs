//! Decisions for the build-time model download.
//!
//! `build.rs` shells out to curl. The argument list, the temporary path, and
//! the cleanup rules live here so tests can check them without a download.

use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Extra attempts after the first transfer. Five retries bound a transient
/// failure instead of retrying without a limit.
pub const DOWNLOAD_RETRIES: u32 = 5;

/// Seconds curl may spend opening the connection. A stalled handshake fails
/// the attempt instead of hanging the build.
pub const DOWNLOAD_CONNECT_TIMEOUT_SECS: u32 = 30;

/// Seconds curl may spend on one transfer attempt.
///
/// The pinned weights are about 512 MB. Half an hour still finishes on a slow
/// link, and a stalled body cannot hang the build past this cap.
pub const DOWNLOAD_MAX_TIME_SECS: u32 = 1800;

/// Arguments for one HTTPS download of `url` into `dest`.
///
/// `--retry` counts extra attempts. Curl retries timeouts and a few HTTP
/// statuses on its own; `--retry-all-errors` also retries transient connection
/// failures. `--connect-timeout` and `--max-time` bound each attempt.
/// `--proto =https` and `--proto-redir =https` reject any non-HTTPS URL or
/// redirect.
pub fn curl_download_args(dest: &Path, url: &str) -> Vec<OsString> {
    let mut args = Vec::with_capacity(16);
    args.extend([
        OsString::from("-fsSL"),
        OsString::from("--retry"),
        OsString::from(DOWNLOAD_RETRIES.to_string()),
        OsString::from("--retry-all-errors"),
        OsString::from("--connect-timeout"),
        OsString::from(DOWNLOAD_CONNECT_TIMEOUT_SECS.to_string()),
        OsString::from("--max-time"),
        OsString::from(DOWNLOAD_MAX_TIME_SECS.to_string()),
        OsString::from("--proto"),
        OsString::from("=https"),
        OsString::from("--proto-redir"),
        OsString::from("=https"),
        OsString::from("-o"),
    ]);
    args.push(dest.as_os_str().to_os_string());
    args.push(OsString::from(url));
    args
}

/// `{pid}-{seq}`. Digits and a hyphen are legal in file names on Windows and Unix.
pub fn download_token(pid: u32, seq: u64) -> String {
    format!("{pid}-{seq}")
}

/// A token unique inside this process, and across processes that are alive
/// together (each has its own pid).
pub fn next_download_token() -> String {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    download_token(std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed))
}

/// `{file_name}.{token}.download` inside `cache`, never in another directory.
///
/// The name stays in the cache directory so the later rename does not cross
/// volumes (Windows refuses that). Illegal Windows characters and reserved
/// device names are rejected on every platform.
pub fn download_temp_path(cache: &Path, file_name: &str, token: &str) -> io::Result<PathBuf> {
    let temp_name = format!("{file_name}.{token}.download");
    if !is_portable_file_name(&temp_name) {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            format!("temporary file name is not portable: {temp_name}"),
        ));
    }
    Ok(cache.join(temp_name))
}

/// Remove a temporary download. Missing is success: a failed curl may not
/// have created the file, and a retry must not fail on that.
pub fn remove_temp_file(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

/// Move a verified `tmp` onto `dest` by renaming inside one directory.
///
/// An existing destination is replaced without removing it first, so another
/// build reading a file that was already verified does not observe `NotFound`.
/// Unix uses `rename`. Windows uses `MoveFileExW` with
/// `MOVEFILE_REPLACE_EXISTING` and `MOVEFILE_WRITE_THROUGH`. On failure only
/// the temporary file is removed.
pub fn install_verified_temp(tmp: &Path, dest: &Path) -> io::Result<()> {
    if !same_directory(tmp, dest) {
        let _ = remove_temp_file(tmp);
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "temporary file must be renamed inside the cache directory",
        ));
    }
    if let Err(err) = replace_same_directory(tmp, dest) {
        let _ = remove_temp_file(tmp);
        return Err(err);
    }
    Ok(())
}

/// Replace `dest` with `tmp` in one step. `dest` is not unlinked first.
#[cfg(not(windows))]
fn replace_same_directory(tmp: &Path, dest: &Path) -> io::Result<()> {
    fs::rename(tmp, dest)
}

#[cfg(windows)]
const MOVEFILE_REPLACE_EXISTING: u32 = 0x1;
#[cfg(windows)]
const MOVEFILE_WRITE_THROUGH: u32 = 0x8;

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn MoveFileExW(existing_file: *const u16, new_file: *const u16, flags: u32) -> i32;
}

/// Replace `dest` with `tmp` in one step. `dest` is not unlinked first.
///
/// `MOVEFILE_REPLACE_EXISTING` overwrites an existing file.
/// `MOVEFILE_WRITE_THROUGH` flushes a copy-and-delete move before returning.
#[cfg(windows)]
fn replace_same_directory(tmp: &Path, dest: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;

    let existing: Vec<u16> = tmp.as_os_str().encode_wide().chain(Some(0)).collect();
    let new: Vec<u16> = dest.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: both buffers are NUL-terminated and live until `MoveFileExW` returns.
    // The call does not retain the pointers.
    let moved = unsafe {
        MoveFileExW(
            existing.as_ptr(),
            new.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if moved == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// Return the verified cache path of `name`, downloading into a unique
/// temporary file when the cached bytes are missing or do not match
/// `expected_sha256`. A failed download or a mismatched hash removes that
/// temporary file and leaves any previous destination in place.
pub fn ensure_cached_file(
    cache: &Path,
    name: &str,
    expected_sha256: &str,
    token: &str,
    mut download: impl FnMut(&Path) -> io::Result<()>,
    hash: impl Fn(&Path) -> String,
) -> io::Result<PathBuf> {
    if !is_portable_file_name(name) {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            format!("model file name is not portable: {name}"),
        ));
    }
    let dest = cache.join(name);
    if dest.is_file() && hash(&dest) == expected_sha256 {
        return Ok(dest);
    }
    // Reserve the name before curl runs. A name that already exists belongs
    // to another build or a crashed one, so it is left in place and a new
    // token is used.
    let tmp = reserve_unique_temp(cache, name, token)?;
    if let Err(err) = download(&tmp) {
        let _ = remove_temp_file(&tmp);
        return Err(err);
    }
    let actual = hash(&tmp);
    if actual != expected_sha256 {
        let _ = remove_temp_file(&tmp);
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            format!("SHA-256 mismatch for {name}: expected {expected_sha256}, got {actual}"),
        ));
    }
    install_verified_temp(&tmp, &dest)?;
    Ok(dest)
}

fn reserve_unique_temp(cache: &Path, name: &str, token: &str) -> io::Result<PathBuf> {
    let mut token = token.to_string();
    for _ in 0..16 {
        let tmp = download_temp_path(cache, name, &token)?;
        match reserve_temp(&tmp) {
            Ok(()) => return Ok(tmp),
            Err(err) if err.kind() == ErrorKind::AlreadyExists => {
                token = next_download_token();
            }
            Err(err) => return Err(err),
        }
    }
    Err(io::Error::new(
        ErrorKind::AlreadyExists,
        "could not reserve a unique temporary file in the model cache",
    ))
}

fn reserve_temp(path: &Path) -> io::Result<()> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map(drop)
}

fn same_directory(left: &Path, right: &Path) -> bool {
    match (left.parent(), right.parent()) {
        (Some(left), Some(right)) => left == right,
        _ => false,
    }
}

/// ASCII letters, digits, `.`, `_` and `-` only, and not a Windows device name.
/// The check runs on Linux too, so a name that Windows would reject never
/// reaches a Windows build.
fn is_portable_file_name(name: &str) -> bool {
    const RESERVED: &[&str] = &[
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.ends_with('.')
        || name.ends_with(' ')
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    {
        return false;
    }
    let stem = name.split('.').next().unwrap_or(name);
    if RESERVED
        .iter()
        .any(|reserved| stem.eq_ignore_ascii_case(reserved))
    {
        return false;
    }
    let mut components = Path::new(name).components();
    matches!(components.next(), Some(Component::Normal(_))) && components.next().is_none()
}
