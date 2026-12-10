//! Enables the Skia renderers where the target has a static libnskia.
//!
//! rustolonia-nskia-sys reports `DEP_NSKIA_AVAILABLE=1` when it linked
//! libnskia and `0` on targets without one (Linux musl, iOS, Android, the
//! browser). The `skia` feature compiles Skia on the CPU (`cfg(rustolonia_skia)`)
//! only in the first case, so it can stay on for every target, and Skia on
//! the GPU (`cfg(rustolonia_skia_gpu)`) when windows are built too.

use std::env;

fn main() {
    println!("cargo:rustc-check-cfg=cfg(rustolonia_skia)");
    println!("cargo:rustc-check-cfg=cfg(rustolonia_skia_gpu)");
    let available = env::var_os("CARGO_FEATURE_SKIA").is_some()
        && env::var("DEP_NSKIA_AVAILABLE").as_deref() == Ok("1");
    if !available {
        return;
    }
    println!("cargo:rustc-cfg=rustolonia_skia");
    let os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let env_ = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    // glutin is a dependency on these targets only (see Cargo.toml).
    let gl_target = os == "windows" || os == "macos" || (os == "linux" && env_ == "gnu");
    if env::var_os("CARGO_FEATURE_WINDOWING").is_some() && gl_target {
        println!("cargo:rustc-cfg=rustolonia_skia_gpu");
    }
}
