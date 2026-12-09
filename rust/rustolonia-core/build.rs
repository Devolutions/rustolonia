//! Enables the Skia renderer where the target has a static libnskia.
//!
//! rustolonia-nskia-sys reports `DEP_NSKIA_AVAILABLE=1` when it linked
//! libnskia and `0` on targets without one (Linux musl, iOS, Android, the
//! browser). The `nskia` feature compiles the renderer (`cfg(rustolonia_nskia)`)
//! only in the first case, so it can stay on for every target.

use std::env;

fn main() {
    println!("cargo:rustc-check-cfg=cfg(rustolonia_nskia)");
    println!("cargo:rustc-check-cfg=cfg(rustolonia_nskia_gpu)");
    let available = env::var_os("CARGO_FEATURE_NSKIA").is_some()
        && env::var("DEP_NSKIA_AVAILABLE").as_deref() == Ok("1");
    if !available {
        return;
    }
    println!("cargo:rustc-cfg=rustolonia_nskia");
    if env::var_os("CARGO_FEATURE_NSKIA_GPU").is_some()
        && env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("emscripten")
    {
        println!("cargo:rustc-cfg=rustolonia_nskia_gpu");
    }
}
