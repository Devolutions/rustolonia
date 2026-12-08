//! `FontFeatures` and `FontVariations` parsing.

use rustolonia_core::text::{parse_font_features, TextStyle};

#[test]
fn font_features_parse_the_avalonia_syntax() {
    rustolonia_theme_fluent::register();
    let f = parse_font_features("+liga, -kern, ss01=2, smcp[1:3], calt=off, tnum=on, bad, x=1");
    assert_eq!(
        f,
        vec![
            (*b"liga", 1),
            (*b"kern", 0),
            (*b"ss01", 2),
            (*b"smcp", 1),
            (*b"calt", 0),
            (*b"tnum", 1),
        ]
    );
}

#[test]
fn font_variations_pick_weight_width_and_slant() {
    rustolonia_theme_fluent::register();
    let mut s = TextStyle::default();
    s.apply_variations("wght=700, wdth=75,slnt=-10,opsz=12");
    assert_eq!(s.weight, 700);
    assert_eq!(s.stretch, 3);
    assert!(s.italic);
    let mut s = TextStyle::default();
    s.apply_variations("wdth=bad,ital=0");
    assert_eq!(s.stretch, 5);
    assert!(!s.italic);
}
