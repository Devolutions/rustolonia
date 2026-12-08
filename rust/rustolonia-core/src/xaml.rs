//! Runtime AXAML loader: parses Avalonia XAML into element trees, styles,
//! resources and templates, resolving markup extensions (`Binding`,
//! `StaticResource`, `DynamicResource`, `TemplateBinding`, `x:Static`, ...).

use crate::binding::{self, Binding, Mode, Source};
use crate::data::Converter;
use crate::geom::*;
use crate::props::{self, p, Prop, PropType};
use crate::resources::{self, ResourceDict};
use crate::style::{self, Selector, Setter, SetterValue, Style, Styles};
use crate::template::{Template, TemplateKind};
use crate::tree::{Layer, NodeId, Ui};
use crate::types;
use crate::value::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

pub const NS_AVALONIA: &str = "https://github.com/avaloniaui";
pub const NS_X: &str = "http://schemas.microsoft.com/winfx/2006/xaml";

#[derive(Debug)]
pub struct XElement {
    pub ns: Rc<str>,
    pub name: Rc<str>,
    pub attrs: Vec<XAttr>,
    pub children: Vec<XChild>,
    pub prefixes: Rc<Vec<(String, String)>>,
}

#[derive(Debug, Clone)]
pub struct XAttr {
    pub ns: Rc<str>,
    pub name: Rc<str>,
    pub value: Rc<str>,
}

#[derive(Debug, Clone)]
pub enum XChild {
    Element(Rc<XElement>),
    Text(Rc<str>),
}

impl XElement {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|a| &*a.name == name && (a.ns.is_empty() || &*a.ns == NS_AVALONIA))
            .map(|a| &*a.value)
    }

    pub fn x_attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|a| &*a.name == name && &*a.ns == NS_X)
            .map(|a| &*a.value)
    }

    pub fn elements(&self) -> impl Iterator<Item = &Rc<XElement>> {
        self.children.iter().filter_map(|c| match c {
            XChild::Element(e) => Some(e),
            _ => None,
        })
    }

    pub fn text(&self) -> String {
        self.children
            .iter()
            .filter_map(|c| match c {
                XChild::Text(t) => Some(&**t),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("")
    }

    pub fn is_x(&self) -> bool {
        &*self.ns == NS_X
    }

    /// Resolves a prefix declared in scope.
    pub fn namespace_of(&self, prefix: &str) -> Option<&str> {
        self.prefixes
            .iter()
            .find(|(p, _)| p == prefix)
            .map(|(_, u)| u.as_str())
    }
}

pub fn parse_xml(text: &str) -> Result<Rc<XElement>, String> {
    let doc = roxmltree::Document::parse_with_options(
        text,
        roxmltree::ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        },
    )
    .map_err(|e| e.to_string())?;
    Ok(convert(doc.root_element()))
}

fn convert(node: roxmltree::Node) -> Rc<XElement> {
    let prefixes: Vec<(String, String)> = node
        .namespaces()
        .map(|ns| (ns.name().unwrap_or("").to_string(), ns.uri().to_string()))
        .collect();
    let prefixes = Rc::new(prefixes);
    // White space between inlines is a space in the text, as Avalonia's
    // white-space-significant `InlineCollection` keeps it.
    let inline_content = node
        .children()
        .any(|c| c.is_element() && is_inline(c.tag_name().name()));
    let mut children = Vec::new();
    for child in node.children() {
        if child.is_element() {
            children.push(XChild::Element(convert(child)));
        } else if child.is_text() {
            let t = child.text().unwrap_or("");
            if !t.trim().is_empty() || inline_content && !t.is_empty() {
                children.push(XChild::Text(Rc::from(t)));
            }
        }
    }
    Rc::new(XElement {
        ns: Rc::from(node.tag_name().namespace().unwrap_or("")),
        name: Rc::from(node.tag_name().name()),
        attrs: node
            .attributes()
            .map(|a| XAttr {
                ns: Rc::from(a.namespace().unwrap_or("")),
                name: Rc::from(a.name()),
                value: Rc::from(a.value()),
            })
            .collect(),
        children,
        prefixes,
    })
}

// ----- markup extensions -----------------------------------------------------

#[derive(Clone, Debug)]
pub enum MArg {
    Str(String),
    Ext(Box<Markup>),
}

impl MArg {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            MArg::Str(s) => Some(s),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Markup {
    pub name: String,
    pub positional: Vec<MArg>,
    pub named: Vec<(String, MArg)>,
}

impl Markup {
    pub fn get(&self, key: &str) -> Option<&MArg> {
        self.named
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v)
    }

    pub fn first(&self) -> Option<&MArg> {
        self.positional.first()
    }
}

pub fn is_markup(s: &str) -> bool {
    let t = s.trim_start();
    t.starts_with('{') && !t.starts_with("{}")
}

pub fn parse_markup(s: &str) -> Option<Markup> {
    let chars: Vec<char> = s.trim().chars().collect();
    let (m, _) = parse_markup_at(&chars, 0)?;
    Some(m)
}

fn parse_markup_at(chars: &[char], mut i: usize) -> Option<(Markup, usize)> {
    if chars.get(i) != Some(&'{') {
        return None;
    }
    i += 1;
    while i < chars.len() && chars[i].is_whitespace() {
        i += 1;
    }
    let start = i;
    while i < chars.len() && !chars[i].is_whitespace() && chars[i] != '}' && chars[i] != ',' {
        i += 1;
    }
    let name: String = chars[start..i].iter().collect();
    // `{rust:RustBinding Member}` (Avalonia.Rust's binding to a dynamic Rust
    // view model) is a member-path binding like any other here.
    let name = match name.rsplit_once(':') {
        Some((_, "RustBinding" | "RustBindingExtension")) => "Binding".to_string(),
        _ => name,
    };
    let mut m = Markup {
        name,
        positional: Vec::new(),
        named: Vec::new(),
    };
    loop {
        while i < chars.len() && (chars[i].is_whitespace() || chars[i] == ',') {
            i += 1;
        }
        if i >= chars.len() {
            return Some((m, i));
        }
        if chars[i] == '}' {
            return Some((m, i + 1));
        }
        // Read a key or positional value.
        let (value, next) = read_marg(chars, i)?;
        i = next;
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        if chars.get(i) == Some(&'=') {
            i += 1;
            while i < chars.len() && chars[i].is_whitespace() {
                i += 1;
            }
            let (v, next) = read_marg(chars, i)?;
            i = next;
            let key = match value {
                MArg::Str(k) => k,
                MArg::Ext(_) => return None,
            };
            m.named.push((key.trim().to_string(), v));
        } else {
            m.positional.push(value);
        }
    }
}

fn read_marg(chars: &[char], mut i: usize) -> Option<(MArg, usize)> {
    if chars.get(i) == Some(&'{') {
        let (m, next) = parse_markup_at(chars, i)?;
        return Some((MArg::Ext(Box::new(m)), next));
    }
    if chars.get(i) == Some(&'\'') {
        let start = i + 1;
        i += 1;
        let mut s = String::new();
        while i < chars.len() && chars[i] != '\'' {
            if chars[i] == '\\' && i + 1 < chars.len() {
                i += 1;
            }
            s.push(chars[i]);
            i += 1;
        }
        let _ = start;
        return Some((MArg::Str(s), i + 1));
    }
    let mut s = String::new();
    let mut depth = 0;
    while i < chars.len() {
        let c = chars[i];
        if depth == 0 && (c == ',' || c == '}' || c == '=') {
            break;
        }
        if c == '\\' && i + 1 < chars.len() {
            s.push(chars[i + 1]);
            i += 2;
            continue;
        }
        if c == '[' || c == '(' {
            depth += 1;
        }
        if c == ']' || c == ')' {
            depth -= 1;
        }
        s.push(c);
        i += 1;
    }
    Some((MArg::Str(s.trim().to_string()), i))
}

// ----- context ----------------------------------------------------------------

/// Application hooks for types and extensions the core does not know.
pub trait XamlHooks {
    /// Creates a non-control object (`local:MyConverter`, generated menus).
    fn create_object(&self, _ui: &mut Ui, _type_name: &str, _el: &XElement) -> Option<Value> {
        None
    }
    /// Resolves `{x:Static prefix:Type.Member}`.
    fn static_member(&self, _name: &str) -> Option<Value> {
        None
    }
    /// Handles an unknown markup extension on `(node, prop)`. Return true if
    /// handled.
    fn markup_extension(
        &self,
        _ui: &mut Ui,
        _node: NodeId,
        _prop: Prop,
        _m: &Markup,
    ) -> Option<Value> {
        None
    }
    /// Called after an `x:Class` root element is built.
    fn class_loaded(&self, _ui: &mut Ui, _node: NodeId, _class: &str) {}
    /// Binds an event attribute (`DoubleTapped="OnOpen"`) to code-behind.
    fn event_handler(&self, _ui: &mut Ui, _node: NodeId, _event: &str, _handler: &str) {}
}

pub struct NoHooks;
impl XamlHooks for NoHooks {}

pub struct XamlContext {
    pub base_dir: Option<PathBuf>,
    pub hooks: Rc<dyn XamlHooks>,
    /// `x:Class` full name -> root element, for user controls.
    pub classes: RefCell<HashMap<String, Rc<XElement>>>,
}

impl XamlContext {
    pub fn new(hooks: Rc<dyn XamlHooks>) -> Rc<Self> {
        Rc::new(XamlContext {
            base_dir: None,
            hooks,
            classes: RefCell::new(HashMap::new()),
        })
    }

    pub fn with_base(hooks: Rc<dyn XamlHooks>, base_dir: PathBuf) -> Rc<Self> {
        Rc::new(XamlContext {
            base_dir: Some(base_dir),
            hooks,
            classes: RefCell::new(HashMap::new()),
        })
    }

    pub fn register_class(&self, root: Rc<XElement>) {
        if let Some(class) = root.x_attr("Class") {
            self.classes.borrow_mut().insert(class.to_string(), root);
        }
    }

    fn find_class(&self, simple_or_full: &str) -> Option<Rc<XElement>> {
        let classes = self.classes.borrow();
        if let Some(c) = classes.get(simple_or_full) {
            return Some(c.clone());
        }
        classes
            .iter()
            .find(|(k, _)| k.rsplit('.').next() == Some(simple_or_full))
            .map(|(_, v)| v.clone())
    }
}

// ----- loader ------------------------------------------------------------------

struct Loader<'a> {
    ui: &'a mut Ui,
    ctx: Rc<XamlContext>,
    templated_parent: Option<NodeId>,
    temp_links: Vec<NodeId>,
    scope_root: Option<NodeId>,
    /// The node whose markup is being evaluated (resource lookup context).
    markup_node: Option<NodeId>,
    /// The theme dictionary being loaded (`Light`, `Dark`, `Default`): its
    /// static resources resolve for that variant, not the current one.
    variant: Option<Rc<str>>,
    /// The resource dictionaries being loaded, innermost last: entries may
    /// refer to earlier entries of the same document.
    loading: Vec<Rc<ResourceDict>>,
}

/// Loads a document whose root is a control; returns the root node.
pub fn load(ui: &mut Ui, ctx: &Rc<XamlContext>, text: &str) -> Result<NodeId, String> {
    let root = parse_xml(text)?;
    ctx.register_class(root.clone());
    instantiate(ui, ctx, &root, None, None)
}

/// Builds `el` as a control subtree. `templated_parent` is set for control
/// templates; `context_parent` is used for resource lookup during the build.
pub fn instantiate(
    ui: &mut Ui,
    ctx: &Rc<XamlContext>,
    el: &Rc<XElement>,
    templated_parent: Option<NodeId>,
    context_parent: Option<NodeId>,
) -> Result<NodeId, String> {
    let mut loader = Loader {
        ui,
        ctx: ctx.clone(),
        templated_parent,
        temp_links: Vec::new(),
        scope_root: None,
        markup_node: None,
        variant: None,
        loading: Vec::new(),
    };
    let value = loader.build_object(el, context_parent)?;
    let node = match value {
        Value::Node(n) => n,
        other => {
            // Non-control content: wrap in a TextBlock.
            let tb = loader.ui.create("TextBlock");
            loader
                .ui
                .set(tb, p::TEXT, Value::from(other.display_string()));
            tb
        }
    };
    loader.finish();
    Ok(node)
}

/// Loads a standalone `Styles` / `ResourceDictionary` / `Style` document.
pub fn load_styles(
    ui: &mut Ui,
    ctx: &Rc<XamlContext>,
    text: &str,
) -> Result<(Styles, Rc<ResourceDict>), String> {
    let root = parse_xml(text)?;
    let mut loader = Loader {
        ui,
        ctx: ctx.clone(),
        templated_parent: None,
        temp_links: Vec::new(),
        scope_root: None,
        markup_node: None,
        variant: None,
        loading: Vec::new(),
    };
    let mut styles = Styles::default();
    let dict = ResourceDict::new();
    match &*root.name {
        "Styles" => {
            loader.load_styles_into(&root, &mut styles, None, false)?;
            for el in root.elements() {
                if &*el.name == "Styles.Resources" {
                    for d in el.elements() {
                        loader.load_resources_into(d, &dict, None)?;
                    }
                }
            }
        }
        "ResourceDictionary" => loader.load_resources_into(&root, &dict, None)?,
        "Style" | "ControlTheme" => loader.load_style(&root, &mut styles, None, None, false)?,
        other => return Err(format!("unsupported style root {other}")),
    }
    loader.finish();
    Ok((styles, dict))
}

/// Evaluates a markup string (e.g. a tree template's `ItemsSource`) against `data`.
pub fn evaluate_detached_markup(
    ui: &mut Ui,
    _ctx: &Rc<XamlContext>,
    holder: NodeId,
    markup: &str,
    data: &Value,
) -> Value {
    let Some(m) = parse_markup(markup) else {
        return Value::Null;
    };
    let Ok(b) = build_binding(&m, None) else {
        return Value::Null;
    };
    let mut b = b;
    if matches!(b.source, Source::DataContext) {
        b.source = Source::Value(data.clone());
    }
    binding::evaluate_detached(ui, holder, p::ITEMS_SOURCE, &b).unwrap_or_default()
}

impl<'a> Loader<'a> {
    fn finish(&mut self) {
        for n in std::mem::take(&mut self.temp_links) {
            if let Some(node) = self.ui.try_node_mut(n) {
                if node.parent.is_some() || node.logical_parent.is_some() {
                    node.inheritance_parent = None;
                }
            }
        }
    }

    fn is_avalonia_ns(ns: &str) -> bool {
        ns == NS_AVALONIA
            || ns.starts_with("using:Avalonia")
            || ns.starts_with("clr-namespace:Avalonia")
    }

    /// Builds any object element.
    fn build_object(&mut self, el: &Rc<XElement>, parent: Option<NodeId>) -> Result<Value, String> {
        let name = &*el.name;
        if el.is_x() {
            if name == "Array" {
                // `x:Array`: a list of its items.
                let mut values = Vec::new();
                for c in el.elements() {
                    values.push(self.build_object(c, parent)?);
                }
                return Ok(Value::List(crate::data::VecList::from_vec(values)));
            }
            return Ok(self.build_x_primitive(el));
        }
        let ns = &*el.ns;
        let avalonia = Self::is_avalonia_ns(ns) || ns.is_empty();
        if avalonia && matches!(name, "StaticResource" | "DynamicResource") {
            // `<StaticResource x:Key="A" ResourceKey="B"/>`: an alias, the value of B.
            let key = el.attr("ResourceKey").unwrap_or("");
            return Ok(self.lookup_resource(parent, key).unwrap_or_else(|| {
                log_warn(&format!("{name} '{key}' not found"));
                Value::Null
            }));
        }
        // Avalonia's `StringFormatConverter` (the Fluent and Simple
        // progress bar text): the first value formats the others.
        if name == "StringFormatConverter" {
            return Ok(Value::Any(Rc::new(binding::MultiConverterResource(
                Rc::new(binding::StringFormatConverter),
            ))));
        }
        if avalonia || ns.starts_with("clr-namespace:System") || ns.starts_with("using:System") {
            if let Some(v) = self.build_builtin_object(el, parent)? {
                return Ok(v);
            }
        }
        if !avalonia {
            // Application types: a user control with an x:Class, or a hook.
            let full = format!(
                "{}.{}",
                ns.trim_start_matches("using:")
                    .trim_start_matches("clr-namespace:")
                    .split(';')
                    .next()
                    .unwrap_or(""),
                name
            );
            if let Some(class_root) = self
                .ctx
                .find_class(&full)
                .or_else(|| self.ctx.find_class(name))
            {
                return self.build_user_control(el, &class_root, &full, parent);
            }
            let hooks = self.ctx.hooks.clone();
            if let Some(v) = hooks.create_object(self.ui, name, el) {
                if let Value::Node(n) = v {
                    self.link(n, parent);
                    self.apply_element(n, el)?;
                }
                return Ok(v);
            }
            if name.ends_with("Converter") {
                return Ok(Value::Converter(Rc::new(IdentityConverter)));
            }
        }
        let ty = types::lookup(name).unwrap_or_else(|| types::register(name, "UserControl"));
        let node = self.ui.create_type(ty);
        self.link(node, parent);
        self.apply_element(node, el)?;
        Ok(Value::Node(node))
    }

    fn link(&mut self, node: NodeId, parent: Option<NodeId>) {
        if let Some(parent) = parent {
            if let Some(n) = self.ui.try_node_mut(node) {
                if n.parent.is_none() && n.inheritance_parent.is_none() {
                    n.inheritance_parent = Some(parent);
                    self.temp_links.push(node);
                }
            }
        }
        if let Some(tp) = self.templated_parent {
            if let Some(n) = self.ui.try_node_mut(node) {
                n.templated_parent = Some(tp);
            }
        }
    }

    /// The layer a XAML attribute value goes to: values set on a control
    /// template's own parts sit below style triggers, as in Avalonia, so a
    /// `:checked /template/` style can override them.
    fn value_layer(&self, node: NodeId) -> Layer {
        match self.templated_parent {
            Some(tp)
                if self
                    .ui
                    .try_node(node)
                    .is_some_and(|n| n.templated_parent == Some(tp)) =>
            {
                Layer::Template
            }
            _ => Layer::Local,
        }
    }

    fn set_value(&mut self, node: NodeId, prop: Prop, v: Value) {
        let layer = self.value_layer(node);
        self.ui.set_layer(node, prop, layer, Some(v));
    }

    fn build_user_control(
        &mut self,
        usage: &Rc<XElement>,
        class_root: &Rc<XElement>,
        class: &str,
        parent: Option<NodeId>,
    ) -> Result<Value, String> {
        let base = types::lookup(&class_root.name)
            .map(|t| t.name)
            .unwrap_or("UserControl");
        let simple = class.rsplit('.').next().unwrap_or(class);
        let ty = types::register(simple, base);
        let node = self.ui.create_type(ty);
        self.link(node, parent);
        // The class's own content lives in its own name scope.
        let saved_tp = self.templated_parent.take();
        let saved_scope = self.scope_root.take();
        self.ui.set_name_scope(node);
        self.scope_root = Some(node);
        self.apply_element(node, class_root)?;
        self.scope_root = saved_scope;
        self.templated_parent = saved_tp;
        let hooks = self.ctx.hooks.clone();
        hooks.class_loaded(self.ui, node, class);
        // Usage-site attributes (but not children) apply on top.
        self.apply_attributes(node, usage)?;
        Ok(Value::Node(node))
    }

    fn build_x_primitive(&mut self, el: &XElement) -> Value {
        let text = el.text();
        match &*el.name {
            "String" => Value::from(text),
            "Double" | "Single" | "Decimal" => {
                parse_f64(&text).map(Value::Double).unwrap_or(Value::Null)
            }
            "Int32" | "Int64" | "Int16" => text
                .trim()
                .parse::<i64>()
                .map(Value::Int)
                .unwrap_or(Value::Null),
            "Boolean" => Value::Bool(text.trim().eq_ignore_ascii_case("true")),
            "Null" => Value::Null,
            _ => Value::from(text),
        }
    }

    /// Non-control objects known to the core. Returns `None` for controls.
    fn build_builtin_object(
        &mut self,
        el: &Rc<XElement>,
        parent: Option<NodeId>,
    ) -> Result<Option<Value>, String> {
        let name = &*el.name;
        let ctx_node = parent;
        let v = match name {
            "Transitions" => Value::Any(Rc::new(Self::load_transitions(el))),
            "CrossFade" | "PageSlide" | "CompositePageTransition" | "Rotate3DTransition" => {
                match Self::load_page_transition(el) {
                    Some(t) => Value::Any(Rc::new(t)),
                    None => Value::Null,
                }
            }
            "Animation" => Value::Any(Rc::new(self.load_animation(el, parent)?)),
            "SolidColorBrush" => {
                let color = self
                    .attr_value(el, "Color", ctx_node, PropType::Color)
                    .and_then(|v| v.as_color())
                    .or_else(|| Color::parse(&el.text()))
                    .unwrap_or(Color::TRANSPARENT);
                let opacity = el.attr("Opacity").and_then(parse_f64).unwrap_or(1.0);
                Value::Brush(Brush::Solid { color, opacity })
            }
            "LinearGradientBrush" | "RadialGradientBrush" | "ConicGradientBrush" => {
                let mut stops = Vec::new();
                let mut collect = |e: &Rc<XElement>, this: &mut Self| {
                    if &*e.name == "GradientStop" {
                        let color = this
                            .attr_value(e, "Color", ctx_node, PropType::Color)
                            .and_then(|v| v.as_color())
                            .unwrap_or(Color::TRANSPARENT);
                        let offset = e.attr("Offset").and_then(parse_f64).unwrap_or(0.0);
                        stops.push(GradientStop { offset, color });
                    }
                };
                for child in el.elements() {
                    if child.name.ends_with(".GradientStops") {
                        for s in child.elements() {
                            collect(s, self);
                        }
                    } else {
                        collect(child, self);
                    }
                }
                let opacity = el.attr("Opacity").and_then(parse_f64).unwrap_or(1.0);
                let rel = |s: Option<&str>, d: Point| {
                    s.and_then(props::parse_relative_point).unwrap_or(d)
                };
                if name == "LinearGradientBrush" {
                    Value::Brush(Brush::Linear {
                        start: rel(el.attr("StartPoint"), Point::new(0.0, 0.0)),
                        end: rel(el.attr("EndPoint"), Point::new(1.0, 1.0)),
                        stops: Rc::new(stops),
                        opacity,
                    })
                } else {
                    let r = el.attr("RadiusX").or(el.attr("Radius")).and_then(|s| {
                        s.strip_suffix('%')
                            .and_then(|x| x.parse::<f64>().ok().map(|v| v / 100.0))
                            .or_else(|| s.parse().ok())
                    });
                    Value::Brush(Brush::Radial {
                        center: rel(el.attr("Center"), Point::new(0.5, 0.5)),
                        radius_x: r.unwrap_or(0.5),
                        radius_y: r.unwrap_or(0.5),
                        stops: Rc::new(stops),
                        opacity,
                    })
                }
            }
            "Color" => Value::Color(Color::parse(&el.text()).unwrap_or_default()),
            "Thickness" => Value::Thickness(Thickness::parse(&el.text()).unwrap_or_default()),
            "CornerRadius" => {
                Value::CornerRadius(CornerRadius::parse(&el.text()).unwrap_or_default())
            }
            "FontFamily" => Value::from(el.text().trim().to_string()),
            "Double" | "String" | "Boolean" | "Int32" => self.build_x_primitive(el),
            "GridLength" => Value::Any(Rc::new(
                GridLength::parse(&el.text()).unwrap_or(GridLength::AUTO),
            )),
            "RotateTransform" => Value::Transform(Rc::new(Transform::Rotate {
                angle: el.attr("Angle").and_then(parse_f64).unwrap_or(0.0),
            })),
            "ScaleTransform" => Value::Transform(Rc::new(Transform::Scale {
                x: el.attr("ScaleX").and_then(parse_f64).unwrap_or(1.0),
                y: el.attr("ScaleY").and_then(parse_f64).unwrap_or(1.0),
            })),
            "TranslateTransform" => Value::Transform(Rc::new(Transform::Translate {
                x: el.attr("X").and_then(parse_f64).unwrap_or(0.0),
                y: el.attr("Y").and_then(parse_f64).unwrap_or(0.0),
            })),
            "TransformGroup" => {
                let mut items = Vec::new();
                for c in el.elements() {
                    if let Some(Value::Transform(t)) = self.build_builtin_object(c, parent)? {
                        items.push((*t).clone());
                    }
                }
                Value::Transform(Rc::new(Transform::Group(items)))
            }
            "StreamGeometry" | "PathGeometry" | "Geometry" => {
                let text = el
                    .attr("Figures")
                    .map(str::to_string)
                    .unwrap_or_else(|| el.text());
                crate::geometry::Geometry::parse(&text)
                    .map(|g| Value::Geometry(Rc::new(g)))
                    .unwrap_or(Value::Null)
            }
            "EllipseGeometry" => {
                let rect = el.attr("Rect").and_then(parse_numbers);
                let (cx, cy, rx, ry) = match rect.as_deref() {
                    Some([x, y, w, h]) => (x + w / 2.0, y + h / 2.0, w / 2.0, h / 2.0),
                    _ => (
                        0.0,
                        0.0,
                        el.attr("RadiusX").and_then(parse_f64).unwrap_or(0.0),
                        el.attr("RadiusY").and_then(parse_f64).unwrap_or(0.0),
                    ),
                };
                Value::Geometry(Rc::new(crate::geometry::Geometry::ellipse(
                    Point::new(cx, cy),
                    rx,
                    ry,
                )))
            }
            "Bitmap" => el
                .attr("Source")
                .or(el.attr("UriSource"))
                .and_then(resources::load_image)
                .map(Value::Image)
                .unwrap_or(Value::Null),
            "DataTemplate" | "TreeDataTemplate" | "ItemsPanelTemplate" | "ControlTemplate"
            | "FuncDataTemplate" => Value::Template(self.build_template(el)),
            "Style" | "Styles" | "ControlTheme" => {
                let mut styles = Styles::default();
                if name == "Styles" {
                    self.load_styles_into(el, &mut styles, None, false)?;
                } else {
                    self.load_style(el, &mut styles, None, None, false)?;
                }
                Value::Any(Rc::new(RefCell::new(styles)))
            }
            "ResourceDictionary" => {
                let dict = ResourceDict::new();
                self.load_resources_into(el, &dict, parent)?;
                Value::Any(dict)
            }
            "Binding" | "CompiledBinding" | "ReflectionBinding" | "MultiBinding" => {
                Value::Any(Rc::new(self.binding_from_element(el)?))
            }
            "RowDefinition" | "ColumnDefinition" => {
                let key = if name == "RowDefinition" {
                    "Height"
                } else {
                    "Width"
                };
                // A length may come from a resource (Fluent's
                // `{DynamicResource ToggleSwitchPreContentMargin}`): a
                // `GridLength` or a number of pixels.
                let length = |s: &str| -> Option<GridLength> {
                    let Some(m) = parse_markup(s)
                        .filter(|m| matches!(&*m.name, "StaticResource" | "DynamicResource"))
                    else {
                        return GridLength::parse(s);
                    };
                    let key = m.first().or_else(|| m.get("ResourceKey"))?.as_str()?;
                    match self.lookup_resource(ctx_node, key)? {
                        Value::Any(a) => a.downcast_ref::<GridLength>().copied(),
                        v => v.as_f64().map(GridLength::pixel),
                    }
                };
                let mut gl = el
                    .attr(key)
                    .and_then(length)
                    .unwrap_or(GridLength::star(1.0));
                if let Some(m) = el
                    .attr(if name == "RowDefinition" {
                        "MinHeight"
                    } else {
                        "MinWidth"
                    })
                    .and_then(parse_f64)
                {
                    gl.min = m;
                }
                if let Some(m) = el
                    .attr(if name == "RowDefinition" {
                        "MaxHeight"
                    } else {
                        "MaxWidth"
                    })
                    .and_then(parse_f64)
                {
                    gl.max = m;
                }
                if let Some(g) = el.attr("SharedSizeGroup") {
                    gl.group = crate::value::shared_size_group(g);
                }
                Value::Any(Rc::new(gl))
            }
            "KeyBinding"
            | "Design.DataContext"
            | "NativeMenu.Menu"
            | "NativeMenu"
            | "NativeMenuItem"
            | "NativeMenuItemSeparator"
            | "Interaction.Behaviors" => Value::Null,
            "TableViewColumn" => return Ok(Some(self.build_table_column(el, parent)?)),
            _ => return Ok(None),
        };
        Ok(Some(v))
    }

    fn build_table_column(
        &mut self,
        el: &Rc<XElement>,
        parent: Option<NodeId>,
    ) -> Result<Value, String> {
        let node = self.ui.create("TableViewColumn");
        self.link(node, parent);
        self.apply_element(node, el)?;
        Ok(Value::Node(node))
    }

    fn build_template(&mut self, el: &Rc<XElement>) -> Rc<Template> {
        let kind = match &*el.name {
            "ControlTemplate" => TemplateKind::Control,
            "ItemsPanelTemplate" => TemplateKind::ItemsPanel,
            "TreeDataTemplate" => TemplateKind::TreeData,
            _ => TemplateKind::Data,
        };
        let content = el.elements().find(|c| !c.name.contains('.')).cloned();
        let data_type = el
            .x_attr("DataType")
            .or(el.attr("DataType"))
            .map(|s| Rc::from(strip_type_markup(s)));
        Rc::new(Template::Xaml {
            kind,
            content,
            data_type,
            items_source: el.attr("ItemsSource").map(Rc::from),
            target_type: el.attr("TargetType").map(Rc::from),
            ctx: self.ctx.clone(),
        })
    }

    /// Applies attributes and children of `el` to an existing control.
    fn apply_element(&mut self, node: NodeId, el: &Rc<XElement>) -> Result<(), String> {
        // Resources and styles first, so attributes can reference them.
        for child in el.elements() {
            if let Some((_, prop)) = child.name.split_once('.') {
                if prop == "Resources" {
                    let dict = self
                        .ui
                        .node(node)
                        .resources
                        .clone()
                        .unwrap_or_else(ResourceDict::new);
                    for d in child.elements() {
                        if &*d.name == "ResourceDictionary" {
                            self.load_resources_into(d, &dict, Some(node))?;
                        } else {
                            self.load_resource_entry(d, &dict, Some(node))?;
                        }
                    }
                    self.ui.node_mut(node).resources = Some(dict);
                } else if prop == "Styles" {
                    let styles = self
                        .ui
                        .node(node)
                        .styles
                        .clone()
                        .unwrap_or_else(|| Rc::new(RefCell::new(Styles::default())));
                    {
                        let mut s = styles.borrow_mut();
                        self.load_styles_into(child, &mut s, Some(node), false)?;
                    }
                    self.ui.node_mut(node).styles = Some(styles);
                    self.ui.mark_subtree_style_dirty(node);
                }
            }
        }
        self.apply_attributes(node, el)?;
        let kind = self.ui.kind(node);
        if self.build_inline_content(node, el)? {
            return Ok(());
        }
        let mut content_children: Vec<Value> = Vec::new();
        let mut text = String::new();
        for child in &el.children {
            match child {
                XChild::Text(t) => text.push_str(t),
                XChild::Element(c) => {
                    if let Some((owner, prop_name)) = c.name.split_once('.') {
                        if prop_name == "Resources" || prop_name == "Styles" {
                            continue;
                        }
                        self.apply_property_element(node, owner, prop_name, c)?;
                    } else {
                        let v = self.build_object(c, Some(node))?;
                        if !v.is_null() {
                            content_children.push(v);
                        }
                    }
                }
            }
        }
        if !text.trim().is_empty() || (kind == crate::types::Kind::TextBlock && !text.is_empty()) {
            let t = normalize_text(&text);
            match kind {
                crate::types::Kind::TextBlock | crate::types::Kind::TextBox => {
                    self.ui.set(node, p::TEXT, Value::from(t))
                }
                _ => content_children.push(Value::from(t)),
            }
        }
        if !content_children.is_empty() {
            self.set_content_children(node, content_children);
        }
        Ok(())
    }

    fn set_content_children(&mut self, node: NodeId, children: Vec<Value>) {
        let kind = self.ui.kind(node);
        use crate::types::Kind;
        if kind.is_panel() {
            for c in children {
                if let Value::Node(n) = c {
                    self.ui.add_child(node, n);
                }
            }
        } else if kind.is_items_control() || kind == Kind::TableView {
            if kind == Kind::TableView {
                let cols: Vec<Value> = children.into_iter().collect();
                self.ui.set(
                    node,
                    props::prop("Columns"),
                    Value::List(crate::data::VecList::from_vec(cols)),
                );
                return;
            }
            for c in &children {
                if let Value::Node(n) = c {
                    self.ui.node_mut(*n).logical_parent = Some(node);
                }
            }
            self.ui.set(
                node,
                p::ITEMS,
                Value::List(crate::data::VecList::from_vec(children)),
            );
        } else if matches!(
            kind,
            Kind::Border | Kind::Decorator | Kind::Viewbox | Kind::LayoutTransform
        ) {
            if let Some(c) = children.into_iter().next() {
                self.ui.set(node, p::CHILD, c);
            }
        } else if kind == Kind::Track {
            // `Track`'s content is its `Thumb`.
            if let Some(c) = children.into_iter().next() {
                self.ui.set(node, p::THUMB, c);
            }
        } else if let Some(c) = children.into_iter().next() {
            if let Value::Node(n) = c {
                self.ui.node_mut(n).logical_parent = Some(node);
            }
            self.ui.set(node, p::CONTENT, c);
        }
    }

    fn apply_property_element(
        &mut self,
        node: NodeId,
        owner: &str,
        prop_name: &str,
        el: &Rc<XElement>,
    ) -> Result<(), String> {
        let saved = self.markup_node.replace(node);
        let r = self.apply_property_element_inner(node, owner, prop_name, el);
        self.markup_node = saved;
        r
    }

    fn apply_property_element_inner(
        &mut self,
        node: NodeId,
        owner: &str,
        prop_name: &str,
        el: &Rc<XElement>,
    ) -> Result<(), String> {
        let full_name =
            if types::lookup(owner).is_some_and(|t| types::is_a(self.ui.node(node).ty, t.name)) {
                prop_name.to_string()
            } else {
                format!("{owner}.{prop_name}")
            };
        match prop_name {
            "RowDefinitions" | "ColumnDefinitions" => {
                let mut list = Vec::new();
                for c in el.elements() {
                    if let Some(Value::Any(a)) = self.build_builtin_object(c, Some(node))? {
                        if let Some(gl) = a.downcast_ref::<GridLength>() {
                            list.push(*gl);
                        }
                    }
                }
                let prop = if prop_name == "RowDefinitions" {
                    p::ROW_DEFINITIONS
                } else {
                    p::COLUMN_DEFINITIONS
                };
                self.ui.set(node, prop, Value::GridLengths(Rc::new(list)));
                return Ok(());
            }
            "DataTemplates" => {
                let mut templates: Vec<Rc<Template>> = Vec::new();
                for c in el.elements() {
                    if let Value::Template(t) = self.build_object(c, Some(node))? {
                        templates.push(t);
                    }
                }
                self.ui.set(
                    node,
                    props::prop("DataTemplates"),
                    Value::Any(Rc::new(templates)),
                );
                return Ok(());
            }
            "Transitions" => {
                let mut transitions = crate::anim::Transitions::default();
                for c in el.elements() {
                    if &*c.name == "Transitions" {
                        transitions.0.extend(Self::load_transitions(c).0);
                    } else if let Some(t) =
                        crate::anim::transition_from(&|n| c.attr(n).map(str::to_string))
                    {
                        transitions.0.push(t);
                    }
                }
                let layer = self.value_layer(node);
                self.ui.set_layer(
                    node,
                    p::TRANSITIONS,
                    layer,
                    Some(Value::Any(Rc::new(transitions))),
                );
                return Ok(());
            }
            "KeyBindings" | "Behaviors" | "Menu" => return Ok(()),
            _ => {}
        }
        let prop = props::prop(&full_name);
        let elements: Vec<&Rc<XElement>> = el.elements().collect();
        if elements.is_empty() {
            let text = el.text();
            self.set_attr_value(node, prop, &text)?;
            return Ok(());
        }
        if elements.len() == 1 {
            let c = elements[0];
            if matches!(
                &*c.name,
                "Binding" | "CompiledBinding" | "ReflectionBinding" | "MultiBinding"
            ) {
                let b = self.binding_from_element(c)?;
                if is_member_binding(prop) {
                    self.ui.set(node, prop, Value::Any(Rc::new(b)));
                } else {
                    self.ui.set_binding(node, prop, Rc::new(b));
                }
                return Ok(());
            }
            let v = self.build_object(c, Some(node))?;
            if let Value::Node(n) = v {
                self.ui.node_mut(n).logical_parent = Some(node);
            }
            self.ui.set(node, prop, v);
            return Ok(());
        }
        // A collection-valued property element (`Items`, `Columns`, ...).
        let mut values = Vec::new();
        for c in elements {
            let v = self.build_object(c, Some(node))?;
            if let Value::Node(n) = v {
                self.ui.node_mut(n).logical_parent = Some(node);
            }
            values.push(v);
        }
        if prop == p::CHILD || prop == p::CONTENT {
            if let Some(first) = values.into_iter().next() {
                self.ui.set(node, prop, first);
            }
        } else if prop == props::prop("Children") {
            for v in values {
                if let Value::Node(n) = v {
                    self.ui.add_child(node, n);
                }
            }
        } else {
            self.ui.set(
                node,
                prop,
                Value::List(crate::data::VecList::from_vec(values)),
            );
        }
        Ok(())
    }

    fn apply_attributes(&mut self, node: NodeId, el: &XElement) -> Result<(), String> {
        for a in &el.attrs {
            let name = &*a.name;
            let value = &*a.value;
            if &*a.ns == "http://www.w3.org/2000/xmlns/" || name == "xmlns" {
                continue;
            }
            if &*a.ns == NS_X {
                match name {
                    "Name" => self.register_name(node, value),
                    _ => {}
                }
                continue;
            }
            if !a.ns.is_empty() && &*a.ns != NS_AVALONIA {
                // Design-time and ignorable namespaces.
                continue;
            }
            match name {
                "Name" => {
                    self.register_name(node, value);
                    continue;
                }
                "Classes" => {
                    if is_markup(value) {
                        self.set_attr_value(node, p::CLASSES, value)?;
                    } else {
                        for c in value.split_whitespace() {
                            self.ui.add_class(node, c);
                        }
                    }
                    continue;
                }
                _ => {}
            }
            if let Some(class) = name.strip_prefix("Classes.") {
                let prop = props::prop(&format!("Classes.{class}"));
                self.set_attr_value(node, prop, value)?;
                continue;
            }
            // Event handler names bind to code-behind through the hooks.
            if is_event_name(name) && !is_markup(value) {
                let hooks = self.ctx.hooks.clone();
                hooks.event_handler(self.ui, node, name, value);
                continue;
            }
            let prop_name = if let Some((owner, member)) = name.split_once('.') {
                if types::lookup(owner).is_some_and(|t| types::is_a(self.ui.node(node).ty, t.name))
                    && !is_attached_owner(owner)
                {
                    member.to_string()
                } else {
                    name.to_string()
                }
            } else {
                name.to_string()
            };
            let prop = props::prop(&prop_name);
            self.set_attr_value(node, prop, value)?;
        }
        Ok(())
    }

    fn register_name(&mut self, node: NodeId, name: &str) {
        self.ui.set(node, p::NAME, Value::str(name));
        let scope = self
            .scope_root
            .and_then(|r| self.ui.node(r).name_scope.clone())
            .or_else(|| self.templated_parent.and_then(|_| None))
            .or_else(|| self.ui.name_scope_of(node));
        if let Some(scope) = scope {
            scope.borrow_mut().insert(name.to_string(), node);
        }
        if let Some(tp) = self.templated_parent {
            self.ui
                .node_mut(tp)
                .state
                .parts
                .insert(name.to_string(), node);
        }
    }

    /// Sets an attribute string (literal or markup) on `(node, prop)`.
    fn set_attr_value(&mut self, node: NodeId, prop: Prop, raw: &str) -> Result<(), String> {
        if is_member_binding(prop) && !is_markup(raw) {
            // A bare path.
            self.ui.set(node, prop, Value::str(raw));
            return Ok(());
        }
        if is_markup(raw) {
            let m = parse_markup(raw).ok_or_else(|| format!("bad markup '{raw}'"))?;
            return self.apply_markup(node, prop, &m);
        }
        let raw = raw.strip_prefix("{}").unwrap_or(raw);
        let v = props::coerce(prop, Value::str(raw));
        if prop == p::CLASSES {
            if let Value::Strings(list) = &v {
                for c in list.iter() {
                    self.ui.add_class(node, c);
                }
            }
            return Ok(());
        }
        self.set_value(node, prop, v);
        Ok(())
    }

    fn apply_markup(&mut self, node: NodeId, prop: Prop, m: &Markup) -> Result<(), String> {
        let saved = self.markup_node.replace(node);
        let r = self.apply_markup_inner(node, prop, m);
        self.markup_node = saved;
        r
    }

    fn apply_markup_inner(&mut self, node: NodeId, prop: Prop, m: &Markup) -> Result<(), String> {
        match m.name.as_str() {
            "Binding" | "CompiledBinding" | "ReflectionBinding" => {
                let b = build_binding(m, Some(self))?;
                if is_member_binding(prop) {
                    // Applied to each item, not bound to this control.
                    self.ui.set(node, prop, Value::Any(Rc::new(b)));
                } else {
                    self.ui.set_binding(node, prop, Rc::new(b));
                }
            }
            "TemplateBinding" => {
                let Some(src) = m.first().or(m.get("Property")).and_then(MArg::as_str) else {
                    // `{TemplateBinding}`: the templated parent itself (a
                    // popup's `PlacementTarget`).
                    let mut b = build_binding(m, Some(self))?;
                    b.source = Source::TemplatedParent;
                    b.path = binding::Path::default();
                    b.layer = Layer::Template;
                    self.ui.set_binding(node, prop, Rc::new(b));
                    return Ok(());
                };
                let src = props::prop(src.rsplit('.').next().unwrap_or(src));
                if m.get("Converter").is_some() {
                    let mut b = build_binding(m, Some(self))?;
                    b.source = Source::TemplatedParent;
                    b.path = binding::Path {
                        negate: 0,
                        segments: vec![binding::Segment::Member(props::name(src))],
                    };
                    b.layer = Layer::Template;
                    self.ui.set_binding(node, prop, Rc::new(b));
                } else {
                    let two_way = m.get("Mode").and_then(MArg::as_str) == Some("TwoWay");
                    self.ui.set_template_binding_mode(node, prop, src, two_way);
                }
            }
            "StaticResource" | "DynamicResource" => {
                let key = m
                    .first()
                    .or(m.get("ResourceKey"))
                    .and_then(MArg::as_str)
                    .ok_or("resource without key")?
                    .to_string();
                let layer = self.value_layer(node);
                if m.name == "DynamicResource" {
                    crate::controls::track_dynamic_resource(self.ui, node, prop, &key, layer);
                }
                let found = if self.variant.is_some() {
                    self.lookup_resource(Some(node), &key)
                } else {
                    resources::find_resource(self.ui, node, &key)
                        .or_else(|| self.pending_resource(&key))
                };
                match found {
                    Some(v) => self.ui.set_layer(node, prop, layer, Some(v)),
                    None if m.name == "StaticResource" => {
                        log_warn(&format!("StaticResource '{key}' not found"));
                    }
                    None => {}
                }
            }
            _ => {
                let v = self.evaluate_markup_value(node, prop, m)?;
                if let Some(v) = v {
                    if prop == p::CLASSES {
                        return Ok(());
                    }
                    self.set_value(node, prop, v);
                }
            }
        }
        Ok(())
    }

    /// Evaluates a value-producing markup extension (`x:Static`, `x:Null`, ...).
    fn evaluate_markup_value(
        &mut self,
        node: NodeId,
        prop: Prop,
        m: &Markup,
    ) -> Result<Option<Value>, String> {
        Ok(match m.name.as_str() {
            "x:Null" => Some(Value::Null),
            "x:Static" => {
                let member = m.first().and_then(MArg::as_str).unwrap_or("");
                Some(self.static_member(member))
            }
            "x:Type" => m
                .first()
                .and_then(MArg::as_str)
                .map(|t| Value::str(strip_type_markup(t))),
            "x:True" => Some(Value::Bool(true)),
            "x:False" => Some(Value::Bool(false)),
            "OnPlatform" | "OnFormFactor" => match platform_pick(m) {
                Some(MArg::Str(s)) => Some(props::coerce(prop, Value::str(s))),
                Some(MArg::Ext(inner)) => {
                    let inner = (**inner).clone();
                    self.apply_markup(node, prop, &inner)?;
                    None
                }
                None => None,
            },
            _ => {
                let hooks = self.ctx.hooks.clone();
                let v = hooks.markup_extension(self.ui, node, prop, m);
                if v.is_none() {
                    log_warn(&format!("unsupported markup extension {{{}}}", m.name));
                }
                v
            }
        })
    }

    fn static_member(&self, member: &str) -> Value {
        let simple = member.rsplit(':').next().unwrap_or(member);
        if let Some(c) = binding::builtin_converter(simple) {
            return Value::Converter(c);
        }
        match simple {
            "Double.NaN" => return Value::Double(f64::NAN),
            "Double.PositiveInfinity" => return Value::Double(f64::INFINITY),
            "String.Empty" => return Value::str(""),
            // The platform's hotkeys, which Avalonia reads from
            // PlatformHotkeyConfiguration.
            "TextBox.CutGesture" | "TextBox.CopyGesture" | "TextBox.PasteGesture" => {
                let key = match simple {
                    "TextBox.CutGesture" => 'X',
                    "TextBox.CopyGesture" => 'C',
                    _ => 'V',
                };
                let modifier = if cfg!(target_os = "macos") {
                    "Cmd"
                } else {
                    "Ctrl"
                };
                return Value::str(format!("{modifier}+{key}"));
            }
            "Colors.Transparent" | "Brushes.Transparent" => {
                return Value::Brush(Brush::solid(Color::TRANSPARENT))
            }
            _ => {}
        }
        if let Some((owner, name)) = simple.split_once('.') {
            if owner == "Brushes" || owner == "Colors" {
                if let Some(c) = named_color(name) {
                    return Value::Brush(Brush::solid(c));
                }
            }
        }
        self.ctx.hooks.static_member(member).unwrap_or_else(|| {
            log_warn(&format!("x:Static {member} not found"));
            Value::Null
        })
    }

    /// A value for a property used by a non-control object (brush colors).
    fn attr_value(
        &mut self,
        el: &XElement,
        name: &str,
        ctx_node: Option<NodeId>,
        ty: PropType,
    ) -> Option<Value> {
        let raw = el.attr(name)?;
        if is_markup(raw) {
            let m = parse_markup(raw)?;
            match m.name.as_str() {
                "StaticResource" | "DynamicResource" => {
                    let key = m.first().and_then(MArg::as_str)?;
                    return self
                        .lookup_resource(ctx_node, key)
                        .map(|v| props::coerce_to(ty, v));
                }
                "x:Static" => return Some(self.static_member(m.first()?.as_str()?)),
                _ => return None,
            }
        }
        Some(props::coerce_to(ty, Value::str(raw)))
    }

    /// The variant static resources resolve for while loading.
    fn load_variant(&self) -> Rc<str> {
        self.variant
            .clone()
            .unwrap_or_else(|| self.ui.theme.variant.clone())
    }

    /// An entry of a resource dictionary still being loaded.
    fn pending_resource(&self, key: &str) -> Option<Value> {
        let variant = self.load_variant();
        self.loading.iter().rev().find_map(|d| d.get(key, &variant))
    }

    /// A static resource seen while loading: the dictionaries being loaded,
    /// then the element tree from `ctx_node`, the application and the theme.
    /// Inside a theme dictionary the tree is skipped: the lookup is for that
    /// dictionary's variant.
    fn lookup_resource(&self, ctx_node: Option<NodeId>, key: &str) -> Option<Value> {
        if let Some(v) = self.pending_resource(key) {
            return Some(v);
        }
        match ctx_node.filter(|_| self.variant.is_none()) {
            Some(n) => resources::find_resource(self.ui, n, key),
            None => resources::find_app_resource(self.ui, key, &self.load_variant()),
        }
    }

    // ----- resources ---------------------------------------------------------

    fn load_resources_into(
        &mut self,
        el: &Rc<XElement>,
        dict: &Rc<ResourceDict>,
        owner: Option<NodeId>,
    ) -> Result<(), String> {
        self.loading.push(dict.clone());
        let result = self.load_resource_entries(el, dict, owner);
        self.loading.pop();
        result
    }

    fn load_resource_entries(
        &mut self,
        el: &Rc<XElement>,
        dict: &Rc<ResourceDict>,
        owner: Option<NodeId>,
    ) -> Result<(), String> {
        for child in el.elements() {
            match &*child.name {
                "ResourceDictionary.MergedDictionaries" => {
                    for m in child.elements() {
                        let merged = ResourceDict::new();
                        if &*m.name == "ResourceInclude" || &*m.name == "MergeResourceInclude" {
                            if let Some(src) = m.attr("Source") {
                                self.include_resources(src, &merged)?;
                            }
                        } else {
                            self.load_resources_into(m, &merged, owner)?;
                        }
                        dict.merged.borrow_mut().push(merged);
                    }
                }
                "ResourceDictionary.ThemeDictionaries" => {
                    for t in child.elements() {
                        let key = t.x_attr("Key").unwrap_or("Default").to_string();
                        let key = strip_type_markup(&key)
                            .trim_start_matches("x:Static ")
                            .to_string();
                        let key = key.rsplit('.').next().unwrap_or(&key).to_string();
                        let theme = ResourceDict::new();
                        let outer = self.variant.replace(Rc::from(key.as_str()));
                        let result = self.load_resources_into(t, &theme, owner);
                        self.variant = outer;
                        result?;
                        dict.themes.borrow_mut().insert(key, theme);
                    }
                }
                _ => self.load_resource_entry(child, dict, owner)?,
            }
        }
        Ok(())
    }

    fn include_resources(&mut self, src: &str, into: &Rc<ResourceDict>) -> Result<(), String> {
        if let Some(path) = resources::resolve_asset(src).or_else(|| {
            self.ctx
                .base_dir
                .as_ref()
                .map(|b| b.join(src.rsplit('/').next().unwrap_or(src)))
                .filter(|p| p.exists())
        }) {
            let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
            let root = parse_xml(&text)?;
            self.load_resources_into(&root, into, None)?;
        } else {
            log_warn(&format!("ResourceInclude {src} not found"));
        }
        Ok(())
    }

    fn load_resource_entry(
        &mut self,
        child: &Rc<XElement>,
        dict: &Rc<ResourceDict>,
        owner: Option<NodeId>,
    ) -> Result<(), String> {
        let key = child
            .x_attr("Key")
            .map(|k| strip_type_markup(k).to_string())
            .or_else(|| {
                // Implicit keys: data templates by DataType, control themes by TargetType.
                child
                    .x_attr("DataType")
                    .or(child.attr("DataType"))
                    .map(|t| strip_type_markup(t).to_string())
            });
        if &*child.name == "ControlTheme" {
            let mut styles = Styles::default();
            self.load_style(child, &mut styles, None, owner, true)?;
            let themes = Rc::new(RefCell::new(styles));
            if let Some(key) = key {
                dict.insert(key, Value::Any(themes));
            }
            return Ok(());
        }
        let value = self.build_object(child, owner)?;
        // Controls stored as resources must not stay linked to the owner.
        if let Value::Node(n) = &value {
            if let Some(node) = self.ui.try_node_mut(*n) {
                node.inheritance_parent = None;
            }
        }
        match key {
            Some(k) => dict.insert(k, value),
            None => {
                if let Value::Template(t) = &value {
                    // Implicit data template without a key: index by type.
                    if let Some(dt) = t.data_type() {
                        dict.insert(dt.to_string(), value.clone());
                    }
                }
            }
        }
        Ok(())
    }

    // ----- styles -----------------------------------------------------------

    fn load_styles_into(
        &mut self,
        el: &Rc<XElement>,
        styles: &mut Styles,
        owner: Option<NodeId>,
        theme: bool,
    ) -> Result<(), String> {
        for child in el.elements() {
            match &*child.name {
                "Style" | "ControlTheme" => self.load_style(child, styles, None, owner, theme)?,
                "Styles" => self.load_styles_into(child, styles, owner, theme)?,
                "StyleInclude" => {
                    if let Some(src) = child.attr("Source") {
                        if let Some(path) = resources::resolve_asset(src) {
                            let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
                            let root = parse_xml(&text)?;
                            self.load_styles_into(&root, styles, owner, theme)?;
                        }
                    }
                }
                // A registered theme, which the element selects (theme.rs).
                n if crate::theme::request_from_xaml(n) => {}
                // Themes the core does not have registered.
                "FluentTheme" | "SimpleTheme" | "DataGridTheme" => {}
                n if n.ends_with(".Resources") => {
                    let dict = ResourceDict::new();
                    for d in child.elements() {
                        if &*d.name == "ResourceDictionary" {
                            self.load_resources_into(d, &dict, owner)?;
                        } else {
                            self.load_resource_entry(d, &dict, owner)?;
                        }
                    }
                    styles.push(Rc::new(Style {
                        selectors: Vec::new(),
                        setters: Vec::new(),
                        is_theme: theme,
                        resources: Some(dict),
                        animations: Vec::new(),
                    }));
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn load_style(
        &mut self,
        el: &Rc<XElement>,
        out: &mut Styles,
        parent: Option<&[Selector]>,
        owner: Option<NodeId>,
        theme: bool,
    ) -> Result<(), String> {
        let is_theme = theme || &*el.name == "ControlTheme";
        let selectors: Vec<Selector> = if &*el.name == "ControlTheme" {
            let target = el
                .attr("TargetType")
                .map(strip_type_markup)
                .unwrap_or("Control");
            vec![style::parse_selector(target, None)?]
        } else {
            match el.attr("Selector") {
                Some(s) => style::parse_selector_list(s, parent)
                    .map_err(|e| format!("selector '{s}': {e}"))?,
                None => parent.map(|p| p.to_vec()).unwrap_or_default(),
            }
        };
        if &*el.name == "ControlTheme" {
            if let Some(based_on) = el.attr("BasedOn") {
                // Inline the base theme's styles first.
                if let Some(m) = parse_markup(based_on) {
                    if let Some(key) = m.first().and_then(MArg::as_str) {
                        let variant = self.ui.theme.variant.clone();
                        let base = match owner {
                            Some(o) => resources::find_resource(self.ui, o, key),
                            None => resources::find_app_resource(self.ui, key, &variant),
                        };
                        if let Some(Value::Any(a)) = base {
                            if let Some(s) = a.downcast_ref::<RefCell<Styles>>() {
                                out.extend(&s.borrow());
                            }
                        }
                    }
                }
            }
        }
        let mut setters = Vec::new();
        let mut nested: Vec<Rc<XElement>> = Vec::new();
        let mut resources_dict = None;
        let mut animations = Vec::new();
        for child in el.elements() {
            match &*child.name {
                "Setter" => {
                    if let Some(s) = self.load_setter(child, owner)? {
                        setters.push(s);
                    }
                }
                "Style" => nested.push(child.clone()),
                n if n.ends_with(".Resources") => {
                    let dict = ResourceDict::new();
                    for d in child.elements() {
                        if &*d.name == "ResourceDictionary" {
                            self.load_resources_into(d, &dict, owner)?;
                        } else {
                            self.load_resource_entry(d, &dict, owner)?;
                        }
                    }
                    resources_dict = Some(dict);
                }
                n if n.ends_with(".Setters") => {
                    for s in child.elements() {
                        if let Some(s) = self.load_setter(s, owner)? {
                            setters.push(s);
                        }
                    }
                }
                n if n.ends_with(".Animations") => {
                    for a in child.elements() {
                        if &*a.name == "Animation" {
                            animations.push(Rc::new(self.load_animation(a, owner)?));
                        }
                    }
                }
                _ => {}
            }
        }
        out.push(Rc::new(Style {
            selectors: selectors.clone(),
            setters,
            is_theme,
            resources: resources_dict,
            animations,
        }));
        for n in nested {
            self.load_style(&n, out, Some(&selectors), owner, is_theme)?;
        }
        Ok(())
    }

    /// An `Animation` element with its key frames.
    fn load_animation(
        &mut self,
        el: &Rc<XElement>,
        owner: Option<NodeId>,
    ) -> Result<crate::anim::Animation, String> {
        let mut anim = crate::anim::Animation::from_attrs(&|n| el.attr(n).map(str::to_string));
        for kf in el.elements() {
            let frames: Vec<&Rc<XElement>> = if kf.name.ends_with(".Children") {
                kf.elements().collect()
            } else {
                vec![kf]
            };
            for kf in frames {
                if &*kf.name != "KeyFrame" {
                    continue;
                }
                let cue = kf
                    .attr("Cue")
                    .map(crate::anim::Animation::parse_cue)
                    .or_else(|| {
                        // KeyTime is an offset into the duration.
                        kf.attr("KeyTime")
                            .and_then(crate::anim::parse_duration)
                            .map(|t| (t / anim.duration.max(1e-9)).clamp(0.0, 1.0))
                    })
                    .unwrap_or(0.0);
                let mut setters = Vec::new();
                for s in kf.elements() {
                    if let Some(s) = self.load_setter(s, owner)? {
                        setters.push((s.prop, s.value));
                    }
                }
                anim.keyframes.push(crate::anim::KeyFrame { cue, setters });
            }
        }
        Ok(anim)
    }

    /// The value of a `Transitions` element.
    fn load_transitions(el: &Rc<XElement>) -> crate::anim::Transitions {
        let mut list = Vec::new();
        for t in el.elements() {
            if t.name.ends_with("Transition") {
                if let Some(t) = crate::anim::transition_from(&|n| t.attr(n).map(str::to_string)) {
                    list.push(t);
                }
            }
        }
        crate::anim::Transitions(list)
    }

    /// A page transition element (`CrossFade`, `PageSlide`,
    /// `CompositePageTransition`, `Rotate3DTransition`).
    fn load_page_transition(el: &Rc<XElement>) -> Option<crate::anim::PageTransition> {
        if &*el.name == "CompositePageTransition" {
            let mut items = Vec::new();
            for c in el.elements() {
                let children: Vec<&Rc<XElement>> = if c.name.ends_with(".PageTransitions") {
                    c.elements().collect()
                } else {
                    vec![c]
                };
                for c in children {
                    if let Some(t) = Self::load_page_transition(c) {
                        items.push(t);
                    }
                }
            }
            return Some(crate::anim::PageTransition::Composite(items));
        }
        crate::anim::PageTransition::from_element(&el.name, &|n| el.attr(n).map(str::to_string))
    }

    fn load_setter(
        &mut self,
        el: &Rc<XElement>,
        owner: Option<NodeId>,
    ) -> Result<Option<Setter>, String> {
        let Some(prop_name) = el.attr("Property") else {
            return Ok(None);
        };
        let prop_name = prop_name.rsplit(':').next().unwrap_or(prop_name);
        let prop_name = match prop_name.split_once('.') {
            Some((owner_type, member))
                if types::lookup(owner_type).is_some() && !is_attached_owner(owner_type) =>
            {
                member
            }
            _ => prop_name,
        };
        let prop = props::prop(prop_name);
        let value = if let Some(raw) = el.attr("Value") {
            if is_markup(raw) {
                let mut m = parse_markup(raw).ok_or("bad setter markup")?;
                // A setter takes the branch for this platform as its value.
                let mut picked = None;
                while matches!(m.name.as_str(), "OnPlatform" | "OnFormFactor") {
                    match platform_pick(&m) {
                        Some(MArg::Ext(inner)) => m = (**inner).clone(),
                        Some(MArg::Str(s)) => {
                            picked = Some(SetterValue::Raw(Rc::from(s.as_str())));
                            break;
                        }
                        None => return Ok(None),
                    }
                }
                if let Some(v) = picked {
                    v
                } else {
                    match m.name.as_str() {
                        "StaticResource" | "DynamicResource" => SetterValue::Resource {
                            key: Rc::from(m.first().and_then(MArg::as_str).unwrap_or("")),
                        },
                        "Binding" | "CompiledBinding" | "ReflectionBinding" => {
                            SetterValue::Binding(Rc::new(build_binding(&m, Some(self))?))
                        }
                        "TemplateBinding" => self.template_binding_setter(&m)?,
                        "x:Null" => SetterValue::Value(Value::Null),
                        "x:Static" => SetterValue::Value(
                            self.static_member(m.first().and_then(MArg::as_str).unwrap_or("")),
                        ),
                        _ => {
                            let dummy = owner.unwrap_or_else(|| self.ui.create("Control"));
                            match self.evaluate_markup_value(dummy, prop, &m)? {
                                Some(v) => SetterValue::Value(v),
                                None => return Ok(None),
                            }
                        }
                    }
                }
            } else {
                SetterValue::Raw(Rc::from(raw))
            }
        } else {
            let mut inner: Vec<&Rc<XElement>> = el.elements().collect();
            if let Some(v) = inner.iter().position(|e| e.name.ends_with(".Value")) {
                let holder = inner.remove(v);
                inner = holder.elements().collect();
            }
            match inner.first() {
                Some(c) => {
                    let v = self.build_object(c, owner)?;
                    if let Value::Node(n) = &v {
                        // A control as a setter value is shared; convert to a template.
                        let _ = n;
                        let t = Rc::new(Template::Xaml {
                            kind: TemplateKind::Data,
                            content: Some((*c).clone()),
                            data_type: None,
                            items_source: None,
                            target_type: None,
                            ctx: self.ctx.clone(),
                        });
                        SetterValue::Value(Value::Template(t))
                    } else {
                        SetterValue::Value(v)
                    }
                }
                None => SetterValue::Raw(Rc::from(el.text().as_str())),
            }
        };
        Ok(Some(Setter { prop, value }))
    }

    /// A binding of a `MultiBinding`: a `<Binding>`, or a
    /// `<TemplateBinding Property="..."/>` of the templated parent.
    fn multi_binding_part(&mut self, el: &XElement) -> Result<Binding, String> {
        let mut b = self.binding_from_element(el)?;
        if &*el.name == "TemplateBinding" {
            b.source = Source::TemplatedParent;
            b.path = match el.attr("Property") {
                Some(name) => binding::Path {
                    negate: 0,
                    segments: vec![binding::Segment::Member(Rc::from(
                        name.rsplit('.').next().unwrap_or(name),
                    ))],
                },
                None => binding::Path::default(),
            };
        }
        Ok(b)
    }

    fn binding_from_element(&mut self, el: &XElement) -> Result<Binding, String> {
        // Treat attributes as named markup args.
        let mut m = Markup {
            name: el.name.to_string(),
            positional: Vec::new(),
            named: Vec::new(),
        };
        for a in &el.attrs {
            let v = if is_markup(&a.value) {
                parse_markup(&a.value)
                    .map(|x| MArg::Ext(Box::new(x)))
                    .unwrap_or(MArg::Str(a.value.to_string()))
            } else {
                MArg::Str(a.value.to_string())
            };
            m.named.push((a.name.to_string(), v));
        }
        let mut b = build_binding(&m, Some(self))?;
        if &*el.name == "MultiBinding" {
            let mut parts = Vec::new();
            for c in el.elements() {
                if c.name.ends_with(".Bindings") {
                    for cc in c.elements() {
                        parts.push(Rc::new(self.multi_binding_part(cc)?));
                    }
                } else if matches!(
                    &*c.name,
                    "Binding" | "CompiledBinding" | "ReflectionBinding" | "TemplateBinding"
                ) {
                    parts.push(Rc::new(self.multi_binding_part(c)?));
                }
            }
            let conv = m.get("Converter").and_then(|c| match c {
                MArg::Ext(e) if e.name == "x:Static" => {
                    e.first().and_then(MArg::as_str).and_then(|n| {
                        binding::builtin_multi_converter(n.rsplit(':').next().unwrap_or(n))
                    })
                }
                MArg::Ext(e) if matches!(&*e.name, "StaticResource" | "DynamicResource") => {
                    let key = e.first().and_then(MArg::as_str)?.to_string();
                    binding::multi_converter_of(&self.resolve_resource_value(&key)?)
                }
                _ => None,
            });
            b.multi = Some((parts, conv));
        }
        Ok(b)
    }

    /// A setter's `{TemplateBinding}`: a template binding of the part, or,
    /// with a converter or without a property, a binding to the templated
    /// parent.
    fn template_binding_setter(&mut self, m: &Markup) -> Result<SetterValue, String> {
        let source = m
            .first()
            .or(m.get("Property"))
            .and_then(MArg::as_str)
            .map(|s| props::prop(s.rsplit('.').next().unwrap_or(s)));
        if let (Some(source), None) = (source, m.get("Converter")) {
            return Ok(SetterValue::TemplateBinding {
                source,
                two_way: m.get("Mode").and_then(MArg::as_str) == Some("TwoWay"),
            });
        }
        let mut b = build_binding(m, Some(self))?;
        b.source = Source::TemplatedParent;
        b.path = match source {
            Some(source) => binding::Path {
                negate: 0,
                segments: vec![binding::Segment::Member(props::name(source))],
            },
            None => binding::Path::default(),
        };
        Ok(SetterValue::Binding(Rc::new(b)))
    }

    fn resolve_resource_value(&mut self, key: &str) -> Option<Value> {
        if self.variant.is_some() {
            return self.lookup_resource(None, key);
        }
        if let Some(v) = self.pending_resource(key) {
            return Some(v);
        }
        let variant = self.ui.theme.variant.clone();
        // During loading the scope root (or templated parent) gives context.
        if let Some(n) = self.markup_node {
            if let Some(v) = resources::find_resource(self.ui, n, key) {
                return Some(v);
            }
        }
        let ctx = self.scope_root.or(self.templated_parent);
        match ctx {
            Some(n) => resources::find_resource(self.ui, n, key),
            None => resources::find_app_resource(self.ui, key, &variant),
        }
    }
}

/// Builds a `Binding` from `{Binding ...}` markup.
fn build_binding(m: &Markup, mut loader: Option<&mut Loader>) -> Result<Binding, String> {
    let mut b = Binding::default();
    let path = m
        .first()
        .and_then(MArg::as_str)
        .or(m.get("Path").and_then(MArg::as_str))
        .unwrap_or("");
    let (source, path) = binding::parse_path(path);
    b.path = path;
    if let Some(s) = source {
        b.source = s;
    }
    if let Some(mode) = m.get("Mode").and_then(MArg::as_str) {
        b.mode = match mode {
            "TwoWay" => Mode::TwoWay,
            "OneWay" => Mode::OneWay,
            "OneTime" => Mode::OneTime,
            "OneWayToSource" => Mode::OneWayToSource,
            _ => Mode::Default,
        };
    }
    if let Some(name) = m.get("ElementName").and_then(MArg::as_str) {
        b.source = Source::Element(Rc::from(name));
    }
    if let Some(rs) = m.get("RelativeSource") {
        b.source = match rs {
            MArg::Ext(e) => relative_source(e),
            MArg::Str(s) => match s.as_str() {
                "Self" => Source::SelfNode,
                "TemplatedParent" => Source::TemplatedParent,
                _ => Source::DataContext,
            },
        };
    }
    if let Some(src) = m.get("Source") {
        b.source = match src {
            MArg::Str(s) => Source::Value(Value::str(s)),
            MArg::Ext(e) => match e.name.as_str() {
                "StaticResource" | "DynamicResource" => {
                    let key = e.first().and_then(MArg::as_str).unwrap_or("");
                    let v = loader
                        .as_mut()
                        .and_then(|l| l.resolve_resource_value(key))
                        .unwrap_or_default();
                    Source::Value(v)
                }
                "RelativeSource" => relative_source(e),
                _ => Source::DataContext,
            },
        };
    }
    if let Some(c) = m.get("Converter") {
        b.converter = match c {
            MArg::Ext(e) => match e.name.as_str() {
                "StaticResource" | "DynamicResource" => {
                    let key = e.first().and_then(MArg::as_str).unwrap_or("");
                    match loader.as_mut().and_then(|l| l.resolve_resource_value(key)) {
                        Some(Value::Converter(c)) => Some(c),
                        // A multi-value converter: `MultiBinding` resolves it.
                        Some(v) if binding::multi_converter_of(&v).is_some() => None,
                        _ => {
                            log_warn(&format!("converter resource '{key}' not found"));
                            None
                        }
                    }
                }
                "x:Static" => {
                    let name = e.first().and_then(MArg::as_str).unwrap_or("");
                    let simple = name.rsplit(':').next().unwrap_or(name);
                    binding::builtin_converter(simple).or_else(|| {
                        match loader
                            .as_ref()
                            .and_then(|l| l.ctx.hooks.static_member(name))
                        {
                            Some(Value::Converter(c)) => Some(c),
                            _ => None,
                        }
                    })
                }
                _ => None,
            },
            MArg::Str(_) => None,
        };
    }
    if let Some(cp) = m.get("ConverterParameter") {
        b.converter_parameter = match cp {
            MArg::Str(s) => Value::str(s),
            MArg::Ext(e) if e.name == "x:Null" => Value::Null,
            MArg::Ext(_) => Value::Null,
        };
    }
    if let Some(f) = m.get("FallbackValue") {
        b.fallback = Some(match f {
            MArg::Str(s) => Value::str(s),
            MArg::Ext(_) => Value::Null,
        });
    }
    if let Some(f) = m.get("TargetNullValue") {
        b.target_null = Some(match f {
            MArg::Str(s) => Value::str(s),
            MArg::Ext(_) => Value::Null,
        });
    }
    if let Some(f) = m.get("StringFormat").and_then(MArg::as_str) {
        b.string_format = Some(Rc::from(f));
    }
    Ok(b)
}

fn relative_source(e: &Markup) -> Source {
    let mode = e
        .first()
        .and_then(MArg::as_str)
        .or(e.get("Mode").and_then(MArg::as_str))
        .unwrap_or("FindAncestor");
    match mode {
        "Self" => Source::SelfNode,
        "TemplatedParent" => Source::TemplatedParent,
        _ => {
            let ty = e
                .get("AncestorType")
                .and_then(|a| match a {
                    MArg::Str(s) => Some(s.clone()),
                    MArg::Ext(x) => x.first().and_then(MArg::as_str).map(str::to_string),
                })
                .unwrap_or_else(|| "Control".to_string());
            let level = e
                .get("AncestorLevel")
                .and_then(MArg::as_str)
                .and_then(|l| l.parse().ok())
                .unwrap_or(1);
            Source::Ancestor {
                type_name: Rc::from(strip_type_markup(&ty).rsplit(':').next().unwrap_or(&ty)),
                level,
            }
        }
    }
}

fn strip_type_markup(s: &str) -> &str {
    let s = s.trim();
    let s = s
        .strip_prefix("{x:Type")
        .and_then(|r| r.strip_suffix('}'))
        .map(str::trim)
        .unwrap_or(s);
    s.rsplit(':').next().unwrap_or(s)
}

fn platform_key() -> &'static str {
    if cfg!(windows) {
        "Windows"
    } else if cfg!(target_os = "macos") {
        "macOS"
    } else {
        "Linux"
    }
}

/// The argument `{OnPlatform}` or `{OnFormFactor}` picks here: this
/// platform's, the desktop's, or the default.
fn platform_pick(m: &Markup) -> Option<&MArg> {
    m.get(platform_key())
        .or(m.get("Desktop"))
        .or(m.get("Default"))
        .or(m.first())
}

fn is_inline(name: &str) -> bool {
    matches!(
        name,
        "Run" | "LineBreak" | "Bold" | "Italic" | "Underline" | "Span" | "InlineUIContainer"
    )
}

/// Inline text with each run of white space collapsed to one space, as
/// XAML reads text between inline elements.
fn collapse_white_space(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    let mut space = false;
    for c in t.chars() {
        if c.is_whitespace() {
            if !space {
                out.push(' ');
            }
            space = true;
        } else {
            out.push(c);
            space = false;
        }
    }
    out
}

impl Loader<'_> {
    /// Content of inline elements and of text blocks that hold them: text
    /// becomes `Run`s, elements inlines, in the owner's `Inlines`. Returns
    /// whether `el`'s content was inline content.
    fn build_inline_content(&mut self, node: NodeId, el: &Rc<XElement>) -> Result<bool, String> {
        use crate::types::Kind;
        let kind = self.ui.kind(node);
        let ty = self.ui.type_name(node);
        let holds_inlines = match kind {
            Kind::Inline => matches!(ty, "Span" | "Bold" | "Italic" | "Underline"),
            Kind::TextBlock => el
                .children
                .iter()
                .any(|c| matches!(c, XChild::Element(e) if is_inline(&e.name))),
            _ => false,
        };
        if kind == Kind::Inline && !holds_inlines {
            match ty {
                "Run" => {
                    let text = collapse_white_space(&el.text());
                    if !text.trim().is_empty() {
                        self.ui.set(node, p::TEXT, Value::from(text.trim()));
                    }
                }
                "InlineUIContainer" => {
                    for c in &el.children {
                        if let XChild::Element(c) = c {
                            if c.name.contains('.') {
                                continue;
                            }
                            if let Value::Node(child) = self.build_object(c, Some(node))? {
                                self.ui.set(node, p::CHILD, Value::Node(child));
                            }
                        }
                    }
                }
                _ => {}
            }
            return Ok(true);
        }
        if !holds_inlines {
            return Ok(false);
        }
        let mut items = Vec::new();
        let last = el.children.len().saturating_sub(1);
        for (i, child) in el.children.iter().enumerate() {
            match child {
                XChild::Text(t) => {
                    let mut text = collapse_white_space(t);
                    if i == 0 {
                        text = text.trim_start().to_string();
                    }
                    if i == last {
                        text = text.trim_end().to_string();
                    }
                    if !text.is_empty() {
                        let run = self.ui.create("Run");
                        self.ui.set(run, p::TEXT, Value::from(text));
                        items.push(run);
                    }
                }
                XChild::Element(c) => {
                    if let Some((owner, prop_name)) = c.name.split_once('.') {
                        if prop_name != "Resources" && prop_name != "Styles" {
                            self.apply_property_element(node, owner, prop_name, c)?;
                        }
                        continue;
                    }
                    match self.build_object(c, Some(node))? {
                        Value::Node(n) if self.ui.kind(n) == Kind::Inline => items.push(n),
                        // A control in inline content is embedded.
                        Value::Node(n) => {
                            let host = self.ui.create("InlineUIContainer");
                            self.ui.set(host, p::CHILD, Value::Node(n));
                            items.push(host);
                        }
                        _ => {}
                    }
                }
            }
        }
        for &n in &items {
            self.ui.node_mut(n).logical_parent = Some(node);
        }
        let list = crate::data::VecList::from_vec(items.into_iter().map(Value::Node).collect());
        self.ui.set(node, p::INLINES, Value::List(list));
        Ok(true)
    }
}

fn normalize_text(t: &str) -> String {
    let collapsed: Vec<&str> = t.split_whitespace().collect();
    if t.contains('\n') && collapsed.is_empty() {
        return String::new();
    }
    let mut s = collapsed.join(" ");
    if t.starts_with(' ') && !s.is_empty() && !t.trim_start().is_empty() && t.len() > s.len() {
        // keep inner spacing semantics simple
    }
    if t.trim().is_empty() {
        s = t.replace('\n', "");
    }
    s
}

fn is_event_name(name: &str) -> bool {
    matches!(
        name,
        "Click"
            | "PointerPressed"
            | "PointerReleased"
            | "PointerMoved"
            | "KeyDown"
            | "KeyUp"
            | "Tapped"
            | "DoubleTapped"
            | "SelectionChanged"
            | "TextChanged"
            | "Loaded"
            | "Unloaded"
            | "Opened"
            | "Closed"
            | "Closing"
            | "ValueChanged"
            | "Checked"
            | "Unchecked"
            | "GotFocus"
            | "LostFocus"
            | "PointerEntered"
            | "PointerExited"
            | "PointerWheelChanged"
            | "SizeChanged"
            | "AttachedToVisualTree"
            | "DetachedFromVisualTree"
    )
}

fn is_attached_owner(owner: &str) -> bool {
    matches!(
        owner,
        "Grid"
            | "DockPanel"
            | "Canvas"
            | "ToolTip"
            | "AutomationProperties"
            | "ScrollViewer"
            | "RelativePanel"
            | "NativeMenu"
            | "Interaction"
            | "FlyoutBase"
            | "KeyboardNavigation"
            | "TextOptions"
            | "RenderOptions"
            | "DragDrop"
            | "Design"
            | "Classes"
    )
}

pub struct IdentityConverter;
impl Converter for IdentityConverter {
    fn convert(&self, value: &Value, _: &Value) -> Value {
        value.clone()
    }
}

pub fn log_warn(message: &str) {
    if std::env::var_os("RUSTOLONIA_CORE_QUIET").is_none() {
        eprintln!("[rustolonia-core] {message}");
    }
}

/// Size helpers used by templates authored in Rust.
pub fn thickness(l: f64, t: f64, r: f64, b: f64) -> Value {
    Value::Thickness(Thickness::new(l, t, r, b))
}

/// Properties whose binding is applied to each item rather than bound to
/// the control (`DisplayMemberBinding="{Binding Name}"`).
fn is_member_binding(prop: Prop) -> bool {
    prop == p::DISPLAY_MEMBER_BINDING
        || prop == p::SELECTED_VALUE_BINDING
        || prop == p::VALUE_MEMBER_BINDING
}
