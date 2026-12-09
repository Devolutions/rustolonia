//! Links libnskia unless the `dynamic` feature resolves it at run time.
//!
//! The library is looked up in `NSKIA_NATIVE_DIR`, else in this checkout's
//! `native/out/<rid>` (built by `./build.sh Native`).

use std::env;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-env-changed=NSKIA_NATIVE_DIR");
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let generated = manifest.join("src/generated/mod.rs");
    if !generated.exists() {
        panic!(
            "{} is missing: run ./build.sh GenerateBindings",
            generated.display()
        );
    }
    if env::var_os("CARGO_FEATURE_DYNAMIC").is_some() {
        return;
    }
    let os = env::var("CARGO_CFG_TARGET_OS").unwrap();
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").unwrap().as_str() {
        "aarch64" => "arm64",
        _ => "x64",
    };
    let rid = match os.as_str() {
        "windows" => format!("win-{arch}"),
        "macos" => format!("osx-{arch}"),
        "android" => format!("android-{arch}"),
        _ => format!("linux-{arch}"),
    };
    let dir = env::var_os("NSKIA_NATIVE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| manifest.join("../../native/out").join(&rid));
    // The library and, on Windows, its import library.
    let files: &[&str] = match os.as_str() {
        "windows" => &["libnskia.dll", "libnskia.lib", "libnskia.pdb"],
        "macos" | "ios" => &["libnskia.dylib"],
        _ => &["libnskia.so"],
    };
    // Linked from a copy in OUT_DIR: Cargo puts link directories inside the
    // target directory on the library search path of `cargo test` and
    // `cargo run`, so the binaries find libnskia without PATH changes.
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let mut copied = true;
    for f in files {
        let src = dir.join(f);
        println!("cargo:rerun-if-changed={}", src.display());
        if src.exists() && std::fs::copy(&src, out.join(f)).is_err() {
            copied = false;
        }
    }
    let link_dir = if copied && out.join(files[0]).exists() {
        out
    } else {
        dir.clone()
    };
    println!("cargo:rustc-link-search=native={}", link_dir.display());
    println!("cargo:root={}", dir.display());
    // The Windows import library is libnskia.lib; elsewhere the linker adds
    // the lib prefix to the name.
    let name = if os == "windows" { "libnskia" } else { "nskia" };
    println!("cargo:rustc-link-lib=dylib={name}");
}
