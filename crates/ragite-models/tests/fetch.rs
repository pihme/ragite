//! Offline checks for the build-time model download. No network.

use std::ffi::OsStr;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::thread;

#[path = "../fetch.rs"]
mod fetch;

use fetch::{
    DOWNLOAD_CONNECT_TIMEOUT_SECS, DOWNLOAD_MAX_TIME_SECS, DOWNLOAD_RETRIES, curl_download_args,
    download_temp_path, download_token, ensure_cached_file, install_verified_temp,
    next_download_token, remove_temp_file,
};

/// Reaches the barrier when dropped, so a panic in one download still releases
/// the other thread.
struct Meet<'a>(&'a Barrier);

impl Drop for Meet<'_> {
    fn drop(&mut self) {
        self.0.wait();
    }
}

struct Scratch {
    path: PathBuf,
}

impl Scratch {
    fn new() -> Self {
        static N: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "ragite-fetch-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn flag_value(args: &[std::ffi::OsString], flag: &str) -> String {
    args.windows(2)
        .find(|pair| pair[0] == flag)
        .map(|pair| pair[1].to_string_lossy().into_owned())
        .unwrap_or_else(|| panic!("missing {flag}"))
}

fn assert_portable_name(name: &str) {
    assert!(!name.is_empty(), "{name}");
    assert!(!name.ends_with('.') && !name.ends_with(' '), "{name}");
    assert!(
        name.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')),
        "{name}"
    );
    assert!(
        !name
            .chars()
            .any(|c| matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')),
        "{name}"
    );
    let stem = name.split('.').next().unwrap().to_ascii_uppercase();
    assert!(
        !matches!(
            stem.as_str(),
            "CON"
                | "PRN"
                | "AUX"
                | "NUL"
                | "COM1"
                | "COM2"
                | "COM3"
                | "COM4"
                | "COM5"
                | "COM6"
                | "COM7"
                | "COM8"
                | "COM9"
                | "LPT1"
                | "LPT2"
                | "LPT3"
                | "LPT4"
                | "LPT5"
                | "LPT6"
                | "LPT7"
                | "LPT8"
                | "LPT9"
        ),
        "{name}"
    );
}

#[test]
fn curl_args_retry_timeouts_and_https_only() {
    let dest = Path::new("cache/config.json.1-0.download");
    let url = "https://huggingface.co/minishlab/potion-multilingual-128M/resolve/rev/config.json";
    let args = curl_download_args(dest, url);

    assert_eq!(args[0], "-fsSL");
    let retries: u32 = flag_value(&args, "--retry").parse().unwrap();
    assert!(
        (1..=10).contains(&retries),
        "retries must be bounded: {retries}"
    );
    assert_eq!(retries, DOWNLOAD_RETRIES);
    assert!(args.iter().any(|arg| arg == "--retry-all-errors"));
    let connect: u32 = flag_value(&args, "--connect-timeout").parse().unwrap();
    assert!(connect >= 1, "connection timeout must be set: {connect}");
    assert_eq!(connect, DOWNLOAD_CONNECT_TIMEOUT_SECS);
    let max_time: u32 = flag_value(&args, "--max-time").parse().unwrap();
    assert!(
        max_time >= connect && max_time <= 60 * 60,
        "transfer time must be bounded: {max_time}"
    );
    assert_eq!(max_time, DOWNLOAD_MAX_TIME_SECS);
    assert!(
        args.windows(2)
            .any(|pair| pair[0] == "--proto" && pair[1] == "=https")
    );
    assert!(
        args.windows(2)
            .any(|pair| pair[0] == "--proto-redir" && pair[1] == "=https")
    );
    assert!(!args.iter().any(|arg| arg == "-k" || arg == "--insecure"));
    assert_eq!(args[args.len() - 3].as_os_str(), OsStr::new("-o"));
    assert_eq!(args[args.len() - 2].as_os_str(), dest.as_os_str());
    assert_eq!(args[args.len() - 1].as_os_str(), OsStr::new(url));
}

#[test]
fn temporary_paths_stay_in_the_cache_and_are_unique() {
    let cache = Path::new("target/ragite-model-cache/rev");
    let mut paths = Vec::new();
    for name in ["config.json", "tokenizer.json", "model.safetensors"] {
        for (pid, seq) in [(1, 0), (1, 1), (99, 3)] {
            let token = download_token(pid, seq);
            let path = download_temp_path(cache, name, &token).unwrap();
            assert_eq!(path.parent(), Some(cache));
            let file_name = path.file_name().unwrap().to_str().unwrap();
            assert_portable_name(file_name);
            assert!(file_name.starts_with(name), "{file_name}");
            assert!(file_name.ends_with(".download"), "{file_name}");
            paths.push(path);
        }
    }
    paths.sort();
    paths.dedup();
    assert_eq!(paths.len(), 9);

    let first = next_download_token();
    let second = next_download_token();
    assert_ne!(first, second);
    for token in [first, second] {
        let path = download_temp_path(cache, "model.safetensors", &token).unwrap();
        assert_eq!(path.parent(), Some(cache));
        assert_portable_name(path.file_name().unwrap().to_str().unwrap());
    }
}

#[test]
fn temporary_paths_reject_windows_illegal_names() {
    let cache = Path::new("cache");
    for token in [
        "a:b", "a*b", "a?b", "a\"b", "a<b", "a>b", "a|b", "a/b", "a\\b",
    ] {
        assert!(
            download_temp_path(cache, "model.safetensors", token).is_err(),
            "{token}"
        );
    }
    for name in ["CON", "nul", "COM1", "LPT9"] {
        let err = download_temp_path(cache, name, "1-0").unwrap_err();
        assert_eq!(err.kind(), ErrorKind::InvalidInput);
    }
}

#[test]
fn remove_temp_file_drops_a_partial_download_and_ignores_a_missing_one() {
    let dir = Scratch::new();
    let tmp = dir.path().join("config.json.1-0.download");
    fs::write(&tmp, b"partial").unwrap();
    remove_temp_file(&tmp).unwrap();
    assert!(!tmp.exists());
    remove_temp_file(&tmp).unwrap();
}

#[test]
fn install_moves_the_temp_onto_the_destination_in_the_same_directory() {
    let dir = Scratch::new();
    let tmp = dir.path().join("config.json.4-1.download");
    let dest = dir.path().join("config.json");
    fs::write(&dest, b"stale").unwrap();
    fs::write(&tmp, b"fresh").unwrap();
    install_verified_temp(&tmp, &dest).unwrap();
    assert!(!tmp.exists());
    assert_eq!(fs::read(dest).unwrap(), b"fresh");
}

#[test]
fn install_refuses_a_cross_directory_rename_and_removes_the_temp() {
    let dir = Scratch::new();
    let other = Scratch::new();
    let tmp = dir.path().join("config.json.1-0.download");
    fs::write(&tmp, b"data").unwrap();
    let dest = other.path().join("config.json");
    let err = install_verified_temp(&tmp, &dest).unwrap_err();
    assert_eq!(err.kind(), ErrorKind::InvalidInput);
    assert!(!tmp.exists());
    assert!(!dest.exists());
}

#[test]
fn cache_hit_does_not_download() {
    let dir = Scratch::new();
    let dest = dir.path().join("config.json");
    fs::write(&dest, b"weights").unwrap();
    let mut calls = 0;
    let path = ensure_cached_file(
        dir.path(),
        "config.json",
        "match",
        "1-0",
        |_| {
            calls += 1;
            Ok(())
        },
        |_| "match".into(),
    )
    .unwrap();
    assert_eq!(calls, 0);
    assert_eq!(path, dest);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn a_failed_download_removes_only_the_temporary_file() {
    let dir = Scratch::new();
    let dest = dir.path().join("config.json");
    fs::write(&dest, b"stale").unwrap();
    let err = ensure_cached_file(
        dir.path(),
        "config.json",
        "expected",
        "7-1",
        |tmp| {
            fs::write(tmp, b"partial")?;
            Err(io::Error::other("transient"))
        },
        |_| "unused".into(),
    )
    .unwrap_err();
    assert!(err.to_string().contains("transient"), "{err}");
    assert_eq!(fs::read(&dest).unwrap(), b"stale");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn a_hash_mismatch_removes_the_temporary_file_and_keeps_the_destination() {
    let dir = Scratch::new();
    let dest = dir.path().join("model.safetensors");
    fs::write(&dest, b"stale").unwrap();
    let err = ensure_cached_file(
        dir.path(),
        "model.safetensors",
        "pinned",
        "8-2",
        |tmp| {
            fs::write(tmp, b"tampered")?;
            Ok(())
        },
        |_| "tampered-hash".into(),
    )
    .unwrap_err();
    assert_eq!(err.kind(), ErrorKind::InvalidData);
    assert!(err.to_string().contains("pinned"), "{err}");
    assert!(err.to_string().contains("tampered-hash"), "{err}");
    assert_eq!(fs::read(&dest).unwrap(), b"stale");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn a_verified_download_replaces_the_destination_and_removes_the_temp() {
    let dir = Scratch::new();
    let dest = dir.path().join("tokenizer.json");
    fs::write(&dest, b"stale").unwrap();
    let path = ensure_cached_file(
        dir.path(),
        "tokenizer.json",
        "pinned",
        "3-9",
        |tmp| {
            fs::write(tmp, b"fresh")?;
            Ok(())
        },
        |file| {
            if fs::read(file).unwrap() == b"fresh" {
                "pinned".into()
            } else {
                "other".into()
            }
        },
    )
    .unwrap();
    assert_eq!(path, dest);
    assert_eq!(fs::read(&dest).unwrap(), b"fresh");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn an_existing_temporary_name_is_left_untouched() {
    let dir = Scratch::new();
    let token = "4-0";
    let blocking = download_temp_path(dir.path(), "config.json", token).unwrap();
    fs::write(&blocking, b"other-build").unwrap();
    let path = ensure_cached_file(
        dir.path(),
        "config.json",
        "pinned",
        token,
        |tmp| {
            assert_ne!(tmp, blocking.as_path());
            assert_eq!(fs::read(&blocking).unwrap(), b"other-build");
            fs::write(tmp, b"fresh")?;
            Ok(())
        },
        |file| {
            if fs::read(file).unwrap() == b"fresh" {
                "pinned".into()
            } else {
                "other".into()
            }
        },
    )
    .unwrap();
    assert_eq!(fs::read(path).unwrap(), b"fresh");
    assert_eq!(fs::read(&blocking).unwrap(), b"other-build");
}

#[test]
fn parallel_downloads_do_not_clobber_one_temporary_file() {
    let dir = Scratch::new();
    let barrier = Arc::new(Barrier::new(2));
    let mut handles = Vec::new();
    for id in ["one", "two"] {
        let cache = dir.path().to_path_buf();
        let barrier = Arc::clone(&barrier);
        handles.push(thread::spawn(move || {
            let token = next_download_token();
            ensure_cached_file(
                &cache,
                "model.safetensors",
                id,
                &token,
                |tmp| {
                    // Wait on every exit, including a panic, so the other thread
                    // cannot sit on the barrier forever.
                    let meet = Meet(&barrier);
                    let name = tmp.file_name().unwrap().to_str().unwrap().to_string();
                    assert!(name.contains(&token), "{name}");
                    assert_eq!(tmp.parent(), Some(cache.as_path()));
                    fs::write(tmp, id)?;
                    drop(meet);
                    let got = fs::read(tmp)?;
                    if got != id.as_bytes() {
                        return Err(io::Error::other(format!(
                            "temporary file was overwritten: {}",
                            tmp.display()
                        )));
                    }
                    Ok(())
                },
                |file| String::from_utf8(fs::read(file).unwrap()).unwrap(),
            )
        }));
    }
    for handle in handles {
        handle
            .join()
            .expect("download thread panicked")
            .expect("parallel download failed");
    }
    let dest = fs::read(dir.path().join("model.safetensors")).unwrap();
    assert!(dest == b"one" || dest == b"two", "{dest:?}");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

const VERIFIED: &[u8] = b"verified-bytes";

/// Counts a finished installer on every exit, including a panic, so readers stop.
struct Finish<'a>(&'a AtomicUsize);

impl Drop for Finish<'_> {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::Release);
    }
}

fn classify_cached(file: &Path) -> String {
    match fs::read(file) {
        Ok(bytes) if bytes == VERIFIED => "verified".into(),
        _ => "other".into(),
    }
}

/// After a verified install has been published, only those bytes are allowed.
/// `NotFound` is never allowed: the destination is seeded and then replaced.
fn observe_destination(dest: &Path, published: &AtomicBool) -> io::Result<()> {
    let published = published.load(Ordering::Acquire);
    match fs::read(dest) {
        Ok(bytes) if bytes == VERIFIED || (!published && bytes == b"corrupt") => Ok(()),
        Ok(bytes) => Err(io::Error::other(format!(
            "destination bytes changed: {bytes:?}, published={published}"
        ))),
        Err(err) if err.kind() == ErrorKind::NotFound => {
            Err(io::Error::other("destination disappeared"))
        }
        Err(err) => Err(err),
    }
}

#[test]
fn parallel_installs_keep_a_verified_destination_visible() {
    const INSTALLERS: usize = 8;
    const READERS: usize = 2;
    const ROUNDS: usize = 40;
    let dir = Scratch::new();
    let dest = dir.path().join("model.safetensors");
    fs::write(&dest, b"corrupt").unwrap();

    let ready = Arc::new(Barrier::new(INSTALLERS));
    let published = Arc::new(AtomicBool::new(false));
    let finished = Arc::new(AtomicUsize::new(0));

    thread::scope(|scope| {
        let mut handles = Vec::new();
        for _ in 0..READERS {
            let dest = dest.clone();
            let published = Arc::clone(&published);
            let finished = Arc::clone(&finished);
            handles.push(scope.spawn(move || {
                while finished.load(Ordering::Acquire) < INSTALLERS {
                    observe_destination(&dest, &published)?;
                    thread::yield_now();
                }
                observe_destination(&dest, &published)
            }));
        }
        for _ in 0..INSTALLERS {
            let cache = dir.path().to_path_buf();
            let dest = dest.clone();
            let ready = Arc::clone(&ready);
            let published = Arc::clone(&published);
            let finished = Arc::clone(&finished);
            handles.push(scope.spawn(move || {
                let _done = Finish(&finished);
                ready.wait();
                let token = next_download_token();
                let path = ensure_cached_file(
                    &cache,
                    "model.safetensors",
                    "verified",
                    &token,
                    |tmp| {
                        fs::write(tmp, VERIFIED)?;
                        Ok(())
                    },
                    classify_cached,
                )?;
                published.store(true, Ordering::Release);
                // Re-read as soon as this install returns. Another installer may
                // still be replacing the same path.
                for _ in 0..2000 {
                    observe_destination(&path, &published)?;
                }
                for _ in 0..ROUNDS {
                    let token = next_download_token();
                    let tmp = download_temp_path(&cache, "model.safetensors", &token)?;
                    fs::write(&tmp, VERIFIED)?;
                    install_verified_temp(&tmp, &dest)?;
                    published.store(true, Ordering::Release);
                    observe_destination(&dest, &published)?;
                }
                Ok(())
            }));
        }
        for handle in handles {
            handle
                .join()
                .expect("install thread panicked")
                .expect("parallel install failed");
        }
    });

    assert!(published.load(Ordering::Acquire));
    assert_eq!(fs::read(&dest).unwrap(), VERIFIED);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}
