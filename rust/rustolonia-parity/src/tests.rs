//! Tests of the parts that need no host: the generated ABI table, name
//! mapping, value encoding and comparison.

use crate::{abi, ir, probe, report};
use serde_json::json;

#[test]
fn slot_names_follow_the_abi() {
    assert_eq!(ir::snake("IsHitTestVisible"), "is_hit_test_visible");
    assert_eq!(ir::snake("HotKey"), "hot_key");
    assert_eq!(ir::snake("CanUndo"), "can_undo");
    assert_eq!(ir::snake("UIElement"), "ui_element");
    assert_eq!(ir::snake("Column2"), "column2");
}

#[test]
fn the_table_covers_the_header() {
    let factory = abi::iface("IAvnControlFactory").expect("factory interface");
    let create = factory.slot("create_button").expect("create_button");
    assert_eq!(create.params.len(), 1);
    assert_eq!(create.params[0].mode, abi::Mode::Out);
    assert_eq!(create.params[0].pointee, "IAvnButton*");

    let button = abi::iface("IAvnButton").expect("button interface");
    let set_margin = button.slot("set_margin").expect("set_margin");
    assert_eq!(set_margin.params[0].mode, abi::Mode::Value);
    assert_eq!(set_margin.params[0].pointee, "AvnThickness");
    let set_name = button.slot("set_name").expect("set_name");
    assert_eq!(set_name.params[0].mode, abi::Mode::In);
    assert_eq!(set_name.params[0].pointee, "uint16_t");
    let get_name = button.slot("get_name").expect("get_name");
    assert_eq!(get_name.params[0].pointee, "uint16_t*");
    // Slots keep their vtable index.
    assert!(button.slots.windows(2).all(|w| w[0].index < w[1].index));
}

#[test]
fn struct_mirrors_match_the_c_layout() {
    let t = abi::struct_desc("AvnThickness").unwrap();
    assert_eq!(t.size, 32);
    let r = abi::struct_desc("AvnOptionalRect").unwrap();
    assert_eq!(
        r.fields[1].offset, 8,
        "the rect is 8-byte aligned after has_value"
    );
    let v = abi::struct_desc("AvnVariant").unwrap();
    assert_eq!(v.size, 8 * 4);
}

#[test]
fn iids_use_the_guid_layout() {
    let iid = abi::parse_iid("00000000-0000-0000-C000-000000000046").unwrap();
    assert_eq!(iid, [0, 0, 0, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
    let iid = abi::parse_iid("01020304-0506-0708-090A-0B0C0D0E0F10").unwrap();
    assert_eq!(&iid[0..4], &0x0102_0304u32.to_ne_bytes());
    assert_eq!(iid[8], 0x09);
}

#[test]
fn values_compare_with_a_tolerance() {
    assert!(report::same(&json!(0.1 + 0.2), &json!(0.3)));
    assert!(!report::same(&json!(1.0), &json!(1.5)));
    assert!(report::same(
        &json!({"x": 1.0, "y": [2]}),
        &json!({"y": [2], "x": 1.0})
    ));
    assert!(!report::same(&json!({"x": 1}), &json!({"x": 1, "y": 2})));
}

#[test]
fn enum_samples_differ_from_the_current_value() {
    let e = json!({"isFlags": false, "values": [{"value": 0}, {"value": 1}, {"value": 2}]});
    assert_eq!(probe::next_enum(&e, 0), 1);
    assert_eq!(probe::next_enum(&e, 2), 0);
    let flags = json!({"isFlags": true, "values": [{"value": 0}, {"value": 1}, {"value": 2}, {"value": 3}]});
    assert_eq!(
        probe::next_enum(&flags, 1),
        2,
        "a single flag other than the current one"
    );
}

#[test]
fn structs_round_trip() {
    let v = json!({"has_value": 1, "value": {"x": 1.0, "y": 2.0, "width": 3.0, "height": 4.0}});
    let mut buf = vec![0u64; 8];
    unsafe {
        probe::encode_into("AvnOptionalRect", &v, buf.as_mut_ptr().cast()).unwrap();
        let r = &*(buf.as_ptr() as *const abi::AvnOptionalRect);
        assert_eq!(r.has_value, 1);
        assert_eq!((r.value.x, r.value.height), (1.0, 4.0));
    }
}
