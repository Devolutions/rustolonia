//! The linked static libnskia: it resolves, and it matches these bindings.
//! Built only when build.rs links one (`NSKIA_NATIVE_DIR` or a release).

#[cfg(nskia_linked)]
#[test]
fn the_linked_library_matches_the_bindings() {
    rustolonia_nskia_sys::load().expect("the linked libnskia");
}

/// Whether `RUSTOLONIA_RENDERER` names only Skia renderers (`skia`,
/// `skia-cpu`, `skia-gpu`): the core then refuses to fall back to tiny-skia.
fn skia_required() -> bool {
    std::env::var("RUSTOLONIA_RENDERER").is_ok_and(|v| {
        let names: Vec<String> = v
            .split(',')
            .map(|n| n.trim().to_ascii_lowercase())
            .filter(|n| !n.is_empty())
            .collect();
        !names.is_empty() && names.iter().all(|n| n.starts_with("skia"))
    })
}

/// Fails when `RUSTOLONIA_RENDERER` requires Skia but nothing was linked.
#[test]
fn a_library_is_linked_when_required() {
    if skia_required() {
        assert!(
            cfg!(nskia_linked) || cfg!(feature = "dynamic"),
            "no static libnskia was linked for this target"
        );
    }
}
