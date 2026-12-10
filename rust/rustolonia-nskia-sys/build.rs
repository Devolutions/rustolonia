//! Links the static libnskia of the target (see build_support/native.rs),
//! unless the `dynamic` feature resolves the thunks at run time.
//!
//! Rustolonia's own build script: rust/sync-nskia.ps1 vendors the rest of the
//! crate from NSkia and leaves this file and build_support/ alone.
//!
//! Dependents' build scripts read `DEP_NSKIA_AVAILABLE`: `1` when the thunks
//! can be called, `0` on targets without a static libnskia.

#[path = "build_support/native.rs"]
mod native;

use std::env;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=build_support/native.rs");
    // Set when a static libnskia is linked: tests/linked.rs calls into it.
    println!("cargo::rustc-check-cfg=cfg(nskia_linked)");
    println!("cargo:rerun-if-changed=nskia-checksums.txt");
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let generated = manifest.join("src/generated/mod.rs");
    if !generated.exists() {
        panic!(
            "{} is missing: run rust/sync-nskia.ps1",
            generated.display()
        );
    }
    if env::var_os("CARGO_FEATURE_DYNAMIC").is_some() {
        // libnskia is loaded at run time, if it is there.
        println!("cargo:available=1");
        return;
    }
    // docs.rs only documents the crate: there is nothing to link.
    if env::var_os("DOCS_RS").is_some() {
        println!("cargo:available=1");
        return;
    }

    let target = env::var("TARGET").expect("TARGET");
    let config = native::Config {
        version: env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION"),
        target,
        native_dir: env_var("NSKIA_NATIVE_DIR").map(PathBuf::from),
        no_download: env_var("RUSTOLONIA_NO_DOWNLOAD").is_some_and(|value| is_truthy(&value)),
        offline: env_var("CARGO_NET_OFFLINE").is_some_and(|value| is_truthy(&value)),
        cache_root: cache_root(),
        base_url: env_var("RUSTOLONIA_NSKIA_BASE_URL")
            .unwrap_or_else(|| native::DEFAULT_BASE_URL.to_owned()),
        checksums: checksums(&manifest),
    };
    match native::resolve(&config) {
        Ok(native::Resolution::Found(dir)) => {
            let rid = native::rid_for_target(&config.target).expect("rid");
            if rid.starts_with("win-")
                && !env::var("CARGO_CFG_TARGET_FEATURE")
                    .unwrap_or_default()
                    .split(',')
                    .any(|feature| feature == "crt-static")
            {
                panic!(
                    "rustolonia-nskia-sys: libnskia is built with the static C runtime (/MT); \
                     configure Rust with `-C target-feature=+crt-static` for {} \
                     (see rust/PLATFORMS.md, Skia renderer)",
                    config.target
                );
            }
            link(&dir, rid);
            println!("cargo:rustc-cfg=nskia_linked");
            println!("cargo:available=1");
            println!("cargo:native_dir={}", dir.display());
        }
        Ok(native::Resolution::Unavailable) => println!("cargo:available=0"),
        Ok(native::Resolution::NotReleased(reason)) => {
            println!("cargo:warning={reason}");
            println!("cargo:available=0");
        }
        Err(error) => {
            eprintln!("error: {error}");
            panic!("rustolonia-nskia-sys: {error}");
        }
    }
}

/// Links the static library and the system libraries its link file lists.
fn link(dir: &std::path::Path, rid: &str) {
    println!(
        "cargo:rerun-if-changed={}",
        dir.join(native::LINK_FILE).display()
    );
    let directives = native::validate_dir(dir, rid)
        .unwrap_or_else(|error| panic!("rustolonia-nskia-sys: {error}"));
    println!("cargo:rustc-link-search=native={}", dir.display());
    for directive in directives {
        match directive {
            native::LinkDirective::Static(file) => {
                // -bundle: the archive stays where it is instead of being
                // copied into this crate's rlib.
                let name = native::static_link_name(&file);
                println!("cargo:rustc-link-lib=static:-bundle={name}");
            }
            native::LinkDirective::System(name) => match linux_soname(rid, &name) {
                // The runtime library, so building needs no -dev package.
                Some(soname) => println!("cargo:rustc-link-lib=dylib:+verbatim={soname}"),
                None => println!("cargo:rustc-link-lib=dylib={name}"),
            },
            native::LinkDirective::Framework(name) => {
                println!("cargo:rustc-link-lib=framework={name}")
            }
        }
    }
}

/// The soname of a Linux system library whose unversioned `lib<name>.so`
/// only comes with its development package.
fn linux_soname(rid: &str, name: &str) -> Option<&'static str> {
    if !rid.starts_with("linux-") {
        return None;
    }
    match name {
        "fontconfig" => Some("libfontconfig.so.1"),
        _ => None,
    }
}

/// The checksums shipped with this crate, or `RUSTOLONIA_NSKIA_CHECKSUMS` (a
/// path) to verify libnskia from a custom `RUSTOLONIA_NSKIA_BASE_URL`.
fn checksums(manifest: &std::path::Path) -> String {
    let path = env_var("RUSTOLONIA_NSKIA_CHECKSUMS")
        .map(PathBuf::from)
        .unwrap_or_else(|| manifest.join("nskia-checksums.txt"));
    println!("cargo:rerun-if-changed={}", path.display());
    std::fs::read_to_string(&path).unwrap_or_default()
}

fn cache_root() -> PathBuf {
    if let Some(dir) = env_var("RUSTOLONIA_CACHE_DIR") {
        return PathBuf::from(dir).join("nskia");
    }
    if let Some(dir) = dirs::cache_dir() {
        return dir.join("rustolonia").join("nskia");
    }
    PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR")).join("rustolonia-nskia")
}

/// Reads an env var, treating empty as unset, and tracks it for reruns.
fn env_var(name: &str) -> Option<String> {
    println!("cargo:rerun-if-env-changed={name}");
    env::var(name).ok().filter(|value| !value.is_empty())
}

fn is_truthy(value: &str) -> bool {
    !matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "" | "0" | "false" | "no" | "off"
    )
}
