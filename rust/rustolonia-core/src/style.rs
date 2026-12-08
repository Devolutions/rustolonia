//! Styles and selectors: `Type.class:pseudo#name`, descendant (` `), child
//! (`>`), template (`/template/`), `:is()`, `:not()`, `:nth-child()`,
//! property matches (`[Prop=value]`), nesting (`^`) and selector lists.

use crate::binding::Binding;
use crate::props::{self, Prop};
use crate::tree::{Layer, NodeId, Ui};
use crate::types;
use crate::value::Value;
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Combinator {
    Descendant,
    Child,
    Template,
}

#[derive(Clone, Debug, Default)]
pub struct Simple {
    pub type_name: Option<Rc<str>>,
    pub is_type: bool,
    pub name: Option<Rc<str>>,
    pub classes: Vec<Rc<str>>,
    pub pseudo: Vec<Rc<str>>,
    pub not: Vec<Selector>,
    pub nth: Option<(i64, i64, bool)>,
    pub property: Vec<(Rc<str>, Rc<str>)>,
}

impl Simple {
    /// Whether matching can change while the control lives: style classes
    /// and pseudo-classes, as Avalonia's class activators, and the rest.
    fn has_activator(&self) -> bool {
        !self.classes.is_empty()
            || !self.pseudo.is_empty()
            || !self.not.is_empty()
            || !self.property.is_empty()
            || self.nth.is_some()
    }
}

#[derive(Clone, Debug, Default)]
pub struct Selector {
    /// `(combinator before this part, part)`; the first combinator is ignored.
    pub parts: Vec<(Combinator, Simple)>,
}

impl Selector {
    pub fn has_activator(&self) -> bool {
        self.parts.iter().any(|(_, s)| s.has_activator())
    }

    pub fn target(&self) -> Option<&Simple> {
        self.parts.last().map(|(_, s)| s)
    }
}

#[derive(Clone)]
pub enum SetterValue {
    Value(Value),
    Raw(Rc<str>),
    Resource {
        key: Rc<str>,
    },
    Binding(Rc<Binding>),
    /// `{TemplateBinding Source}` on a template part: the part follows (and,
    /// two-way, writes) the templated parent's `source`.
    TemplateBinding {
        source: Prop,
        two_way: bool,
    },
}

#[derive(Clone)]
pub struct Setter {
    pub prop: Prop,
    pub value: SetterValue,
}

#[derive(Clone)]
pub struct Style {
    /// Alternatives (`A, B`); empty only for container styles.
    pub selectors: Vec<Selector>,
    pub setters: Vec<Setter>,
    /// Theme styles match the target by its style key (nearest built-in type).
    pub is_theme: bool,
    pub resources: Option<Rc<crate::resources::ResourceDict>>,
    /// `Style.Animations`: run while the style applies.
    pub animations: Vec<Rc<crate::anim::Animation>>,
}

#[derive(Default, Clone)]
pub struct Styles {
    pub items: Vec<Rc<Style>>,
    pub version: u64,
}

impl Styles {
    pub fn push(&mut self, style: Rc<Style>) {
        self.items.push(style);
        self.version += 1;
    }

    pub fn extend(&mut self, other: &Styles) {
        self.items.extend(other.items.iter().cloned());
        self.version += 1;
    }
}

// ----- parsing ---------------------------------------------------------------

pub fn parse_selector_list(
    text: &str,
    parent: Option<&[Selector]>,
) -> Result<Vec<Selector>, String> {
    let mut out = Vec::new();
    for alt in split_top_level(text, ',') {
        let alt = alt.trim();
        if alt.is_empty() {
            continue;
        }
        if alt.contains('^') {
            let parents: Vec<Selector> = match parent {
                Some(p) if !p.is_empty() => p.to_vec(),
                _ => vec![Selector::default()],
            };
            for ps in parents {
                out.push(parse_selector(alt, Some(&ps))?);
            }
        } else {
            out.push(parse_selector(alt, None)?);
        }
    }
    Ok(out)
}

fn split_top_level(text: &str, sep: char) -> Vec<&str> {
    let mut depth = 0;
    let mut start = 0;
    let mut out = Vec::new();
    for (i, c) in text.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            c if c == sep && depth == 0 => {
                out.push(&text[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&text[start..]);
    out
}

pub fn parse_selector(text: &str, nesting: Option<&Selector>) -> Result<Selector, String> {
    let mut sel = Selector::default();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    let mut pending = Combinator::Descendant;
    let mut current: Option<Simple> = None;
    let flush = |sel: &mut Selector, current: &mut Option<Simple>, comb: Combinator| {
        if let Some(s) = current.take() {
            sel.parts.push((comb, s));
        }
    };
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            // Descendant unless followed by '>' or '/template/'.
            if current.is_some() {
                flush(&mut sel, &mut current, pending);
                pending = Combinator::Descendant;
            }
            i += 1;
            continue;
        }
        match c {
            '>' => {
                flush(&mut sel, &mut current, pending);
                pending = Combinator::Child;
                i += 1;
            }
            '/' => {
                let rest: String = chars[i..].iter().collect();
                if rest.starts_with("/template/") {
                    flush(&mut sel, &mut current, pending);
                    pending = Combinator::Template;
                    i += "/template/".len();
                } else {
                    return Err(format!("unexpected '/' in selector '{text}'"));
                }
            }
            '^' => {
                let Some(parent) = nesting else {
                    return Err("'^' outside a nested style".into());
                };
                flush(&mut sel, &mut current, pending);
                let mut parts = parent.parts.clone();
                if let Some(first) = parts.first_mut() {
                    first.0 = pending;
                }
                if parts.is_empty() {
                    current = Some(Simple::default());
                } else {
                    // Continue decorating the parent's last part.
                    let last = parts.pop().unwrap();
                    sel.parts.extend(parts);
                    pending = last.0;
                    current = Some(last.1);
                }
                i += 1;
            }
            '.' => {
                let (name, next) = read_ident(&chars, i + 1);
                current
                    .get_or_insert_with(Simple::default)
                    .classes
                    .push(Rc::from(name.as_str()));
                i = next;
            }
            '#' => {
                let (name, next) = read_ident(&chars, i + 1);
                current.get_or_insert_with(Simple::default).name = Some(Rc::from(name.as_str()));
                i = next;
            }
            ':' => {
                let (name, next) = read_ident(&chars, i + 1);
                i = next;
                let simple = current.get_or_insert_with(Simple::default);
                if i < chars.len() && chars[i] == '(' {
                    let (arg, next) = read_parens(&chars, i);
                    i = next;
                    match name.as_str() {
                        "is" => {
                            simple.type_name = Some(Rc::from(strip_ns(arg.trim())));
                            simple.is_type = true;
                        }
                        "not" => simple.not.push(parse_selector(&arg, nesting)?),
                        "nth-child" | "nth-last-child" => {
                            let (a, b) = parse_nth(&arg).ok_or("bad nth-child")?;
                            simple.nth = Some((a, b, name == "nth-last-child"));
                        }
                        _ => simple.pseudo.push(Rc::from(name.as_str())),
                    }
                } else {
                    simple.pseudo.push(Rc::from(name.as_str()));
                }
            }
            '[' => {
                let end = chars[i..]
                    .iter()
                    .position(|c| *c == ']')
                    .ok_or("unclosed [")?
                    + i;
                let inner: String = chars[i + 1..end].iter().collect();
                let (k, v) = inner.split_once('=').ok_or("bad property selector")?;
                current
                    .get_or_insert_with(Simple::default)
                    .property
                    .push((Rc::from(k.trim()), Rc::from(v.trim())));
                i = end + 1;
            }
            _ if c.is_alphanumeric() || c == '_' => {
                let (name, next) = read_type(&chars, i);
                let simple = current.get_or_insert_with(Simple::default);
                simple.type_name = Some(Rc::from(strip_ns(&name)));
                i = next;
            }
            _ => return Err(format!("unexpected '{c}' in selector '{text}'")),
        }
    }
    flush(&mut sel, &mut current, pending);
    if sel.parts.is_empty() {
        return Err(format!("empty selector '{text}'"));
    }
    Ok(sel)
}

fn strip_ns(s: &str) -> &str {
    s.rsplit('|')
        .next()
        .unwrap_or(s)
        .rsplit(':')
        .next()
        .unwrap_or(s)
}

fn read_ident(chars: &[char], mut i: usize) -> (String, usize) {
    let start = i;
    while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '-') {
        i += 1;
    }
    (chars[start..i].iter().collect(), i)
}

fn read_type(chars: &[char], mut i: usize) -> (String, usize) {
    let start = i;
    while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '|') {
        i += 1;
    }
    (chars[start..i].iter().collect(), i)
}

fn read_parens(chars: &[char], i: usize) -> (String, usize) {
    let mut depth = 0;
    let mut j = i;
    while j < chars.len() {
        match chars[j] {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return (chars[i + 1..j].iter().collect(), j + 1);
                }
            }
            _ => {}
        }
        j += 1;
    }
    (chars[i + 1..].iter().collect(), chars.len())
}

fn parse_nth(arg: &str) -> Option<(i64, i64)> {
    let arg = arg.replace(' ', "").to_lowercase();
    match arg.as_str() {
        "odd" => return Some((2, 1)),
        "even" => return Some((2, 0)),
        _ => {}
    }
    if let Some((a, b)) = arg.split_once('n') {
        let a = match a {
            "" | "+" => 1,
            "-" => -1,
            a => a.parse().ok()?,
        };
        let b = if b.is_empty() { 0 } else { b.parse().ok()? };
        Some((a, b))
    } else {
        Some((0, arg.parse().ok()?))
    }
}

// ----- matching --------------------------------------------------------------

/// The built-in type a node is styled as (its own type, or for application
/// types the nearest built-in ancestor type).
fn style_key(ui: &Ui, id: NodeId) -> &'static str {
    let mut ty = ui.node(id).ty;
    loop {
        if !types::is_dynamic(ty.name) {
            return ty.name;
        }
        match ty.base.and_then(types::lookup) {
            Some(b) => ty = b,
            None => return ty.name,
        }
    }
}

pub fn matches(ui: &Ui, id: NodeId, sel: &Selector, theme: bool) -> bool {
    matches_at(ui, id, sel, sel.parts.len() - 1, theme)
}

fn matches_at(ui: &Ui, id: NodeId, sel: &Selector, index: usize, theme: bool) -> bool {
    let (_, simple) = &sel.parts[index];
    if !simple_matches(ui, id, simple, theme && index == sel.parts.len() - 1, theme) {
        return false;
    }
    if index == 0 {
        return true;
    }
    let comb = sel.parts[index].0;
    match comb {
        Combinator::Child => ui
            .logical_parent(id)
            .is_some_and(|p| matches_at(ui, p, sel, index - 1, theme)),
        Combinator::Descendant => {
            let mut cur = ui.logical_parent(id);
            while let Some(c) = cur {
                if matches_at(ui, c, sel, index - 1, theme) {
                    return true;
                }
                cur = ui.logical_parent(c);
            }
            false
        }
        Combinator::Template => ui
            .try_node(id)
            .and_then(|n| n.templated_parent)
            .is_some_and(|tp| matches_at(ui, tp, sel, index - 1, theme)),
    }
}

fn simple_matches(ui: &Ui, id: NodeId, s: &Simple, style_key_match: bool, theme: bool) -> bool {
    let Some(node) = ui.try_node(id) else {
        return false;
    };
    if let Some(t) = &s.type_name {
        if s.is_type {
            if !types::is_a(node.ty, t) {
                return false;
            }
        } else if style_key_match || theme {
            if style_key(ui, id) != &**t && node.ty.name != &**t {
                return false;
            }
        } else if node.ty.name != &**t {
            return false;
        }
    }
    if let Some(n) = &s.name {
        if ui.name_of(id).as_deref() != Some(&**n) {
            return false;
        }
    }
    for c in &s.classes {
        if !node.has_class(c) {
            return false;
        }
    }
    for p in &s.pseudo {
        let bit = match ui.pseudo_bit_lookup(p) {
            Some(b) => b,
            None => return false,
        };
        if node.pseudo & bit == 0 {
            return false;
        }
    }
    for n in &s.not {
        if matches(ui, id, n, theme) {
            return false;
        }
    }
    if let Some((a, b, from_end)) = s.nth {
        let Some(parent) = node.parent else {
            return false;
        };
        let siblings = ui.children(parent);
        let Some(pos) = siblings.iter().position(|c| *c == id) else {
            return false;
        };
        let n = if from_end {
            (siblings.len() - pos) as i64
        } else {
            pos as i64 + 1
        };
        let ok = if a == 0 {
            n == b
        } else {
            (n - b) % a == 0 && (n - b) / a >= 0
        };
        if !ok {
            return false;
        }
    }
    for (k, v) in &s.property {
        let Some(prop) = props::find_prop(k) else {
            return false;
        };
        let actual = ui.get(id, prop);
        let expected = props::coerce(prop, Value::str(&**v));
        if !actual.same(&expected) && actual.display_string() != **v {
            return false;
        }
    }
    true
}

// ----- application -----------------------------------------------------------

/// Re-applies all matching styles to every node marked style-dirty.
pub fn update_styles(ui: &mut Ui) {
    if !ui.any_style_dirty {
        return;
    }
    ui.any_style_dirty = false;
    compute_pseudo_usage(ui);
    let ids = ui.all_ids();
    for id in ids {
        let dirty = ui
            .try_node(id)
            .is_some_and(|n| n.style_dirty && (n.window.is_some() || n.is_root));
        if dirty {
            apply_styles(ui, id);
        }
    }
}

fn compute_pseudo_usage(ui: &mut Ui) {
    let mut ancestor = 0u64;
    let mut template = 0u64;
    let mut all: Vec<Rc<Style>> = Vec::new();
    all.extend(ui.theme_styles.borrow().items.iter().cloned());
    all.extend(ui.app_styles.borrow().items.iter().cloned());
    for id in ui.all_ids() {
        if let Some(s) = &ui.node(id).styles {
            all.extend(s.borrow().items.iter().cloned());
        }
        if let Some(t) = explicit_theme(ui, id) {
            all.extend(t.borrow().items.iter().cloned());
        }
    }
    let mut names: Vec<(Rc<str>, bool)> = Vec::new();
    for style in &all {
        for sel in &style.selectors {
            let n = sel.parts.len();
            for i in 0..n.saturating_sub(1) {
                let next_comb = sel.parts[i + 1].0;
                for p in &sel.parts[i].1.pseudo {
                    names.push((p.clone(), next_comb == Combinator::Template));
                }
            }
        }
    }
    for (name, is_template) in names {
        let bit = ui.pseudo_bit(&name);
        if is_template {
            template |= bit;
        } else {
            ancestor |= bit;
        }
    }
    ui.pseudo_in_ancestor = ancestor;
    ui.pseudo_in_template = template;
}

/// The style lists in scope for a node, outermost first.
fn style_scopes(ui: &Ui, id: NodeId) -> Vec<(Rc<std::cell::RefCell<Styles>>, bool)> {
    let mut chain = Vec::new();
    let mut cur = Some(id);
    while let Some(c) = cur {
        if let Some(s) = ui.try_node(c).and_then(|n| n.styles.clone()) {
            chain.push((s, false));
        }
        cur = ui.logical_parent(c).or_else(|| ui.inheritance_parent(c));
    }
    chain.push((ui.app_styles.clone(), false));
    // `Theme`: a control's own control theme replaces the implicit ones
    // (by type); its template parts see their templated parent's too.
    let mut themes = Vec::new();
    let mut cur = Some(id);
    while let Some(c) = cur {
        if let Some(t) = explicit_theme(ui, c) {
            themes.push(t);
        }
        cur = ui.try_node(c).and_then(|n| n.templated_parent);
    }
    themes.push(ui.theme_styles.clone());
    for t in themes {
        chain.push((t, true));
    }
    chain.reverse();
    chain
}

/// A control's `Theme`, when set to a control theme.
fn explicit_theme(ui: &Ui, id: NodeId) -> Option<Rc<std::cell::RefCell<Styles>>> {
    ui.try_node(id)?;
    match ui.get(id, props::p::THEME) {
        Value::Any(a) => a.downcast::<std::cell::RefCell<Styles>>().ok(),
        _ => None,
    }
}

pub fn apply_styles(ui: &mut Ui, id: NodeId) {
    let mut style_values: HashMap<Prop, (Layer, SetterValue)> = HashMap::new();
    let mut animations: Vec<Rc<crate::anim::Animation>> = Vec::new();
    // With its own `Theme`, the implicit theme of the control's type does
    // not apply to it (its rules about other elements still do).
    let own_theme = explicit_theme(ui, id).is_some();
    for (styles, is_theme) in style_scopes(ui, id) {
        let implicit = own_theme && Rc::ptr_eq(&styles, &ui.theme_styles);
        let styles = styles.borrow();
        for style in &styles.items {
            let theme = is_theme || style.is_theme;
            for sel in &style.selectors {
                if implicit && style.is_theme && sel.parts.len() == 1 {
                    continue;
                }
                if matches(ui, id, sel, theme) {
                    animations.extend(style.animations.iter().cloned());
                    let layer = if sel.has_activator() {
                        Layer::StyleTrigger
                    } else {
                        Layer::Style
                    };
                    for setter in &style.setters {
                        match style_values.get(&setter.prop) {
                            Some((Layer::StyleTrigger, _)) if layer == Layer::Style => {}
                            _ => {
                                style_values.insert(setter.prop, (layer, setter.value.clone()));
                            }
                        }
                    }
                    break;
                }
            }
        }
    }
    let previous = std::mem::take(&mut ui.node_mut(id).style_applied);
    for prop in &previous {
        if !style_values.contains_key(prop) {
            ui.set_layer(id, *prop, Layer::Style, None);
            ui.set_layer(id, *prop, Layer::StyleTrigger, None);
        }
    }
    let previously_bound = std::mem::take(&mut ui.node_mut(id).style_template_bound);
    for prop in &previously_bound {
        if !matches!(
            style_values.get(prop),
            Some((_, SetterValue::TemplateBinding { .. }))
        ) {
            ui.clear_template_binding(id, *prop);
        }
    }
    let mut applied = Vec::with_capacity(style_values.len());
    let mut bound = Vec::new();
    for (prop, (layer, value)) in style_values {
        if let SetterValue::TemplateBinding { source, two_way } = value {
            ui.set_template_binding_mode(id, prop, source, two_way);
            bound.push(prop);
            continue;
        }
        let other = if layer == Layer::Style {
            Layer::StyleTrigger
        } else {
            Layer::Style
        };
        let resolved = resolve_setter_value(ui, id, prop, &value);
        // Clear the other layer first to avoid a transient double value.
        if ui
            .try_node(id)
            .and_then(|n| n.slots.get(&prop))
            .is_some_and(|s| s.values[other as usize].is_some())
        {
            ui.set_layer(id, prop, other, None);
        }
        ui.set_layer(id, prop, layer, resolved);
        applied.push(prop);
    }
    if let Some(n) = ui.try_node_mut(id) {
        n.style_applied = applied;
        n.style_template_bound = bound;
        n.style_dirty = false;
    }
    crate::anim::sync_style_animations(ui, id, &animations);
}

fn resolve_setter_value(ui: &mut Ui, id: NodeId, prop: Prop, value: &SetterValue) -> Option<Value> {
    match value {
        SetterValue::Value(v) => Some(v.clone()),
        SetterValue::Raw(s) => Some(props::coerce(prop, Value::str(&**s))),
        SetterValue::Resource { key } => crate::resources::find_resource(ui, id, key),
        SetterValue::Binding(b) => {
            let b = b.clone();
            Some(crate::binding::evaluate_detached(ui, id, prop, &b).unwrap_or_default())
        }
        SetterValue::TemplateBinding { source, .. } => {
            let tp = ui.node(id).templated_parent?;
            Some(ui.get(tp, *source))
        }
    }
}
