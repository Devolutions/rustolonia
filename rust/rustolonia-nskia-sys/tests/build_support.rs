//! Tests of build_support/native.rs, which build.rs uses to find libnskia.

#[path = "../build_support/native.rs"]
#[allow(dead_code)]
mod native;

use native::{LinkDirective, Resolution};
use std::fs;
use std::path::PathBuf;

#[test]
fn maps_targets_to_the_rids_with_a_static_libnskia() {
    for (target, rid) in [
        ("x86_64-pc-windows-msvc", Some("win-x64")),
        ("aarch64-pc-windows-msvc", Some("win-arm64")),
        ("x86_64-unknown-linux-gnu", Some("linux-x64")),
        ("aarch64-unknown-linux-gnu", Some("linux-arm64")),
        ("x86_64-apple-darwin", Some("osx-x64")),
        ("aarch64-apple-darwin", Some("osx-arm64")),
        ("x86_64-unknown-linux-musl", None),
        ("aarch64-apple-ios", None),
        ("aarch64-linux-android", None),
        ("wasm32-unknown-emscripten", None),
        ("x86_64-pc-windows-gnu", None),
    ] {
        assert_eq!(native::rid_for_target(target), rid, "{target}");
    }
    assert_eq!(native::library_file("win-arm64"), "nskia.lib");
    assert_eq!(native::library_file("osx-x64"), "libnskia.a");
    assert_eq!(native::static_link_name("nskia.lib"), "nskia");
    assert_eq!(native::static_link_name("libnskia.a"), "nskia");
    assert_eq!(
        native::asset_url("https://example.test/dl/", "1.2.3", "linux-x64"),
        "https://example.test/dl/v1.2.3/rustolonia-nskia-1.2.3-linux-x64.tar.gz"
    );
}

#[test]
fn parses_link_files_and_checksums() {
    let directives =
        native::parse_link_file("# comment\nstatic libnskia.a\n\nsystem stdc++\nframework Metal\n")
            .unwrap();
    assert_eq!(
        directives,
        [
            LinkDirective::Static("libnskia.a".into()),
            LinkDirective::System("stdc++".into()),
            LinkDirective::Framework("Metal".into()),
        ]
    );
    assert!(native::parse_link_file("whole-static libnskia.a").is_err());
    assert!(native::parse_link_file("system").is_err());

    let sums = native::parse_checksums("# x\nABCD  *rustolonia-nskia-1-win-x64.tar.gz\n");
    assert_eq!(sums["rustolonia-nskia-1-win-x64.tar.gz"], "abcd");
}

fn scratch(name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("nskia-build-support-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn config(target: &str, native_dir: Option<PathBuf>, checksums: &str) -> native::Config {
    native::Config {
        version: "1.2.3".into(),
        target: target.into(),
        native_dir,
        no_download: false,
        offline: true,
        cache_root: scratch("cache"),
        base_url: native::DEFAULT_BASE_URL.into(),
        checksums: checksums.into(),
    }
}

#[test]
fn resolves_a_local_directory_and_checks_it() {
    let dir = scratch("local");
    let resolve =
        |dir: &PathBuf| native::resolve(&config("x86_64-unknown-linux-gnu", Some(dir.clone()), ""));
    assert!(resolve(&dir).is_err(), "an empty directory is refused");
    fs::write(dir.join("libnskia.a"), b"!<arch>\n").unwrap();
    fs::write(dir.join("nskia-link.txt"), "system m\n").unwrap();
    assert!(resolve(&dir).is_err(), "a link file must name the library");
    fs::write(dir.join("nskia-link.txt"), "static libnskia.a\nsystem m\n").unwrap();
    assert!(matches!(resolve(&dir), Ok(Resolution::Found(found)) if found == dir));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn turns_skia_off_where_there_is_no_library() {
    assert!(matches!(
        native::resolve(&config("x86_64-unknown-linux-musl", None, "")),
        Ok(Resolution::Unavailable)
    ));
    // A version whose release has not pinned its checksums yet.
    assert!(matches!(
        native::resolve(&config("x86_64-unknown-linux-gnu", None, "")),
        Ok(Resolution::NotReleased(_))
    ));
    // A released version, but offline with nothing cached: an error.
    let sums = format!(
        "{}  rustolonia-nskia-1.2.3-linux-x64.tar.gz",
        "0".repeat(64)
    );
    assert!(native::resolve(&config("x86_64-unknown-linux-gnu", None, &sums)).is_err());
}
