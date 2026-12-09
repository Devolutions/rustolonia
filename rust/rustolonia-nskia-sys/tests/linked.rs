//! The linked static libnskia: it resolves, and it matches these bindings.
//! Built only when build.rs links one (`NSKIA_NATIVE_DIR` or a release).

#[cfg(nskia_linked)]
#[test]
fn the_linked_library_matches_the_bindings() {
    rustolonia_nskia_sys::load().expect("the linked libnskia");
}

/// Fails when `RUSTOLONIA_REQUIRE_SKIA` is set but nothing was linked.
#[test]
fn a_library_is_linked_when_required() {
    if std::env::var_os("RUSTOLONIA_REQUIRE_SKIA").is_some_and(|v| v != "0") {
        assert!(
            cfg!(nskia_linked) || cfg!(feature = "dynamic"),
            "no static libnskia was linked for this target"
        );
    }
}
