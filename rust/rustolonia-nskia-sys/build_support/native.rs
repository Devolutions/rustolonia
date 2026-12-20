//! Finds the static libnskia that `build.rs` links, in this order:
//! 1. `NSKIA_NATIVE_DIR`: a directory with the library and `nskia-link.txt`
//!    (a local `./build.sh Native --static` output, CI, a vendored copy).
//! 2. The download cache.
//! 3. A download of `rustolonia-nskia-<version>-<rid>.tar.gz` from the
//!    Rustolonia release, verified against `nskia-checksums.txt`.
//!
//! Targets without a static libnskia (musl, iOS, Android, the browser) link
//! nothing: the Rust core then renders with tiny-skia only.
//!
//! This file must stay self-contained: it is compiled both as part of the
//! build script and (through `#[path]`) into the crate's tests.

use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const DEFAULT_BASE_URL: &str = "https://github.com/Devolutions/rustolonia/releases/download";
pub const LINK_FILE: &str = "nskia-link.txt";

/// The RID of the static libnskia for a Rust target triple, if there is one.
pub fn rid_for_target(target: &str) -> Option<&'static str> {
    let arm64 = target.starts_with("aarch64-");
    if !arm64 && !target.starts_with("x86_64-") {
        return None;
    }
    let rid = if target.ends_with("-pc-windows-msvc") {
        if arm64 {
            "win-arm64"
        } else {
            "win-x64"
        }
    } else if target.ends_with("-apple-darwin") {
        if arm64 {
            "osx-arm64"
        } else {
            "osx-x64"
        }
    } else if target.ends_with("-unknown-linux-gnu") {
        if arm64 {
            "linux-arm64"
        } else {
            "linux-x64"
        }
    } else {
        return None;
    };
    Some(rid)
}

/// The file name of the static library of a RID.
pub fn library_file(rid: &str) -> &'static str {
    if rid.starts_with("win-") {
        "nskia.lib"
    } else {
        "libnskia.a"
    }
}

pub fn asset_name(version: &str, rid: &str) -> String {
    format!("rustolonia-nskia-{version}-{rid}.tar.gz")
}

pub fn asset_url(base_url: &str, version: &str, rid: &str) -> String {
    format!(
        "{}/v{version}/{}",
        base_url.trim_end_matches('/'),
        asset_name(version, rid)
    )
}

/// Parses `sha256sum`-style lines (`<hex>  <file>`), ignoring blanks and
/// `#` comments. File names may carry the binary-mode `*` prefix.
pub fn parse_checksums(text: &str) -> HashMap<String, String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let hash = parts.next()?;
            let file = parts.next()?.trim_start_matches('*');
            Some((file.to_owned(), hash.to_ascii_lowercase()))
        })
        .collect()
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
pub enum LinkDirective {
    /// The static library in the directory, by file name.
    Static(String),
    /// A system library linked by name.
    System(String),
    /// An Apple framework.
    Framework(String),
}

/// Parses `nskia-link.txt`, ignoring blanks and `#` comments.
pub fn parse_link_file(text: &str) -> Result<Vec<LinkDirective>, String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| {
            let (kind, value) = line
                .split_once(char::is_whitespace)
                .map(|(kind, value)| (kind, value.trim().to_owned()))
                .filter(|(_, value)| !value.is_empty())
                .ok_or_else(|| format!("invalid link directive `{line}`"))?;
            match kind {
                "static" => Ok(LinkDirective::Static(value)),
                "system" => Ok(LinkDirective::System(value)),
                "framework" => Ok(LinkDirective::Framework(value)),
                _ => Err(format!("unknown link directive `{line}`")),
            }
        })
        .collect()
}

/// The cargo link name of a static library file (`nskia.lib`, `libnskia.a`).
pub fn static_link_name(file: &str) -> &str {
    if let Some(name) = file.strip_suffix(".lib") {
        name
    } else {
        let name = file.strip_suffix(".a").unwrap_or(file);
        name.strip_prefix("lib").unwrap_or(name)
    }
}

/// Checks that `dir` holds the static library of `rid` and a link file that
/// names it.
pub fn validate_dir(dir: &Path, rid: &str) -> Result<Vec<LinkDirective>, String> {
    let library = library_file(rid);
    if !dir.join(library).is_file() {
        return Err(format!("{} has no {library}", dir.display()));
    }
    let link = dir.join(LINK_FILE);
    let text = fs::read_to_string(&link)
        .map_err(|error| format!("cannot read {}: {error}", link.display()))?;
    let directives =
        parse_link_file(&text).map_err(|error| format!("{}: {error}", link.display()))?;
    if !directives.contains(&LinkDirective::Static(library.to_owned())) {
        return Err(format!("{} does not link {library}", link.display()));
    }
    Ok(directives)
}

pub struct Config {
    pub version: String,
    pub target: String,
    pub native_dir: Option<PathBuf>,
    pub no_download: bool,
    pub offline: bool,
    pub cache_root: PathBuf,
    pub base_url: String,
    pub checksums: String,
}

#[derive(Debug)]
pub enum Resolution {
    /// The directory with the library and its link file.
    Found(PathBuf),
    /// The target has no static libnskia.
    Unavailable,
    /// This version's release ships no libnskia for the target (a version
    /// in development, before its release pins `nskia-checksums.txt`).
    NotReleased(String),
}

pub fn resolve(config: &Config) -> Result<Resolution, String> {
    let Some(rid) = rid_for_target(&config.target) else {
        return Ok(Resolution::Unavailable);
    };
    if let Some(dir) = &config.native_dir {
        validate_dir(dir, rid)
            .map_err(|error| format!("NSKIA_NATIVE_DIR is not usable: {error}"))?;
        return Ok(Resolution::Found(dir.clone()));
    }

    let cache_dir = config.cache_root.join(&config.version).join(rid);
    if validate_dir(&cache_dir, rid).is_ok() {
        return Ok(Resolution::Found(cache_dir));
    }
    let asset = asset_name(&config.version, rid);
    let url = asset_url(&config.base_url, &config.version, rid);
    let Some(checksum) = parse_checksums(&config.checksums).remove(&asset) else {
        return Ok(Resolution::NotReleased(format!(
            "rustolonia-nskia-sys {} ships no libnskia for {rid} ({asset}): Skia is off. \
             Build it with rust/static-deps/nskia/build-nskia.ps1 and set NSKIA_NATIVE_DIR",
            config.version
        )));
    };
    if config.no_download {
        return Err(format!(
            "libnskia for {rid} is not cached in {} and RUSTOLONIA_NO_DOWNLOAD is set; \
             download {url}, extract it and set NSKIA_NATIVE_DIR",
            cache_dir.display()
        ));
    }
    if config.offline {
        return Err(format!(
            "libnskia for {rid} is not cached in {} and cargo is offline; build once \
             online, or download {url}, extract it and set NSKIA_NATIVE_DIR",
            cache_dir.display()
        ));
    }
    let archive = fetch(&url)?;
    let actual = sha256_hex(&archive);
    if actual != checksum {
        return Err(format!(
            "checksum mismatch for {url}: expected {checksum}, got {actual}"
        ));
    }
    install(&archive, &cache_dir, rid)?;
    Ok(Resolution::Found(cache_dir))
}

/// Downloads `url`. `file://` URLs are read directly so release smoke tests
/// can run without a server.
fn fetch(url: &str) -> Result<Vec<u8>, String> {
    if let Some(path) = url.strip_prefix("file://") {
        // file:///C:/x on Windows, file:///x elsewhere.
        let path = if cfg!(windows) {
            path.trim_start_matches('/')
        } else {
            path
        };
        return fs::read(path).map_err(|error| format!("cannot read {url}: {error}"));
    }
    // ureq takes the proxy from the environment (HTTPS_PROXY, NO_PROXY, ...).
    let response = ureq::get(url)
        .call()
        .map_err(|error| format!("failed to download {url}: {error}"))?;
    let mut bytes = Vec::new();
    response
        .into_body()
        .into_reader()
        .take(1024 * 1024 * 1024)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("failed to download {url}: {error}"))?;
    Ok(bytes)
}

/// Extracts `archive` into a private directory beside `destination`, checks
/// it, then renames it into place so concurrent builds never see a partial
/// library.
fn install(archive: &[u8], destination: &Path, rid: &str) -> Result<(), String> {
    let parent = destination
        .parent()
        .ok_or_else(|| format!("invalid cache directory {}", destination.display()))?;
    fs::create_dir_all(parent)
        .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or_default();
    let staging = parent.join(format!(".tmp-{}-{nonce}", std::process::id()));
    let result = (|| {
        tar::Archive::new(flate2::read::GzDecoder::new(archive))
            .unpack(&staging)
            .map_err(|error| format!("cannot extract the libnskia archive: {error}"))?;
        validate_dir(&staging, rid)
            .map_err(|error| format!("the downloaded libnskia is invalid: {error}"))?;
        if destination.exists() {
            // A concurrent build won the race, or an older entry is broken.
            if validate_dir(destination, rid).is_ok() {
                return Ok(());
            }
            fs::remove_dir_all(destination)
                .map_err(|error| format!("cannot replace {}: {error}", destination.display()))?;
        }
        match fs::rename(&staging, destination) {
            Ok(()) => Ok(()),
            Err(_) if validate_dir(destination, rid).is_ok() => Ok(()),
            Err(error) => Err(format!(
                "cannot move libnskia into {}: {error}",
                destination.display()
            )),
        }
    })();
    let _ = fs::remove_dir_all(&staging);
    result
}
