//! `MaskedTextBox`: `ResetOnSpace`, `ResetOnPrompt` and `HidePromptOnLeave`.

use rustolonia_core::controls::composite::{mask_focus_changed, mask_input};
use rustolonia_core::props::p;
use rustolonia_core::tree::{flush_effects, with_ui, NodeId};
use rustolonia_core::xaml::{self, NoHooks, XamlContext};
use rustolonia_core::{controls, Value};
use std::rc::Rc;

const NS: &str = r#"xmlns="https://github.com/avaloniaui" xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml""#;

fn masked(attrs: &str) -> NodeId {
    let text = format!(r#"<Window {NS}><MaskedTextBox Name="M" Mask="000" {attrs}/></Window>"#);
    let w = with_ui(|ui| {
        rustolonia_core::theme::ensure_installed(ui);
        let ctx = XamlContext::new(Rc::new(NoHooks));
        let window = xaml::load(ui, &ctx, &text).unwrap();
        ui.windows.push(window);
        ui.node_mut(window).is_root = true;
        window
    });
    flush_effects();
    with_ui(|ui| {
        controls::reconcile(ui);
        let m = ui.find_name(w, "M").unwrap();
        ui.node_mut(m).state.caret = 0;
        m
    })
}

fn text(m: NodeId) -> String {
    with_ui(|ui| ui.get_string(m, p::TEXT).to_string())
}

#[test]
fn space_and_prompt_reset_the_position() {
    let m = masked("");
    with_ui(|ui| assert!(mask_input(ui, m, "1 2")));
    assert_eq!(text(m), "1_2");
    let m = masked(r#"Text="999""#);
    with_ui(|ui| assert!(mask_input(ui, m, "_")));
    assert_eq!(text(m), "_99");
}

#[test]
fn without_reset_a_space_is_rejected() {
    let m = masked(r#"ResetOnSpace="False""#);
    with_ui(|ui| assert!(mask_input(ui, m, "1 2")));
    assert_eq!(text(m), "12_");
}

#[test]
fn hide_prompt_on_leave() {
    let m = masked(r#"HidePromptOnLeave="True""#);
    with_ui(|ui| assert!(mask_input(ui, m, "1")));
    with_ui(|ui| mask_focus_changed(ui, m, false));
    assert_eq!(text(m), "1  ");
    with_ui(|ui| mask_focus_changed(ui, m, true));
    assert_eq!(text(m), "1__");
    with_ui(|ui| ui.set(m, p::HIDE_PROMPT_ON_LEAVE, Value::Bool(false)));
    with_ui(|ui| mask_focus_changed(ui, m, false));
    assert_eq!(text(m), "1__");
}
