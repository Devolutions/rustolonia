//! Templates: AXAML `DataTemplate`/`ControlTemplate`/`ItemsPanelTemplate`
//! (instantiated by the loader) and native builder templates.

use crate::tree::{NodeId, Ui};
use crate::value::Value;
use crate::xaml::{XElement, XamlContext};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TemplateKind {
    Data,
    Control,
    ItemsPanel,
    TreeData,
}

pub type NativeBuilder = dyn Fn(&mut Ui, Option<NodeId>, &Value) -> Option<NodeId>;

pub enum Template {
    Xaml {
        kind: TemplateKind,
        content: Option<Rc<XElement>>,
        data_type: Option<Rc<str>>,
        /// `TreeDataTemplate.ItemsSource` markup.
        items_source: Option<Rc<str>>,
        target_type: Option<Rc<str>>,
        ctx: Rc<XamlContext>,
    },
    /// Built in Rust (theme templates, code-first templates).
    Native {
        kind: TemplateKind,
        data_type: Option<Rc<str>>,
        build: Rc<NativeBuilder>,
        /// For tree templates: produces the children list of an item.
        children: Option<Rc<dyn Fn(&Ui, &Value) -> Value>>,
    },
}

impl Template {
    pub fn kind(&self) -> TemplateKind {
        match self {
            Template::Xaml { kind, .. } | Template::Native { kind, .. } => *kind,
        }
    }

    pub fn data_type(&self) -> Option<&str> {
        match self {
            Template::Xaml { data_type, .. } | Template::Native { data_type, .. } => {
                data_type.as_deref()
            }
        }
    }

    pub fn native(
        kind: TemplateKind,
        build: impl Fn(&mut Ui, Option<NodeId>, &Value) -> Option<NodeId> + 'static,
    ) -> Rc<Template> {
        Rc::new(Template::Native {
            kind,
            data_type: None,
            build: Rc::new(build),
            children: None,
        })
    }

    /// Whether this template applies to `data` (by `x:DataType`).
    pub fn matches(&self, data: &Value) -> bool {
        match self.data_type() {
            None => true,
            Some(t) => data_type_matches(t, data),
        }
    }

    /// Builds the template's visual tree. `owner` is the templated parent for
    /// control templates, or the container for data templates.
    pub fn build(
        self: &Rc<Self>,
        ui: &mut Ui,
        owner: Option<NodeId>,
        data: &Value,
    ) -> Option<NodeId> {
        match &**self {
            Template::Xaml {
                kind, content, ctx, ..
            } => {
                let content = content.as_ref()?;
                let templated_parent = if *kind == TemplateKind::Control {
                    owner
                } else {
                    None
                };
                let root = match crate::xaml::instantiate(ui, ctx, content, templated_parent, owner)
                {
                    Ok(root) => root,
                    Err(e) => {
                        crate::xaml::log_warn(&format!("template not built: {e}"));
                        return None;
                    }
                };
                if *kind == TemplateKind::Data || *kind == TemplateKind::TreeData {
                    if !matches!(data, Value::Node(_)) {
                        ui.set_layer(
                            root,
                            crate::props::p::DATA_CONTEXT,
                            crate::tree::Layer::Template,
                            Some(data.clone()),
                        );
                    }
                }
                Some(root)
            }
            Template::Native { build, .. } => build(ui, owner, data),
        }
    }

    /// For tree data templates: the child items of `data`.
    pub fn children_of(&self, ui: &mut Ui, holder: NodeId, data: &Value) -> Value {
        match self {
            Template::Xaml {
                items_source: Some(markup),
                ctx,
                ..
            } => crate::xaml::evaluate_detached_markup(ui, ctx, holder, markup, data),
            Template::Native {
                children: Some(f), ..
            } => f(ui, data),
            _ => Value::Null,
        }
    }
}

/// `x:DataType` names compare by simple type name (namespace prefixes ignored).
pub fn data_type_matches(type_name: &str, data: &Value) -> bool {
    let simple = type_name.rsplit([':', '.']).next().unwrap_or(type_name);
    match data {
        Value::Object(o) => {
            let actual = o.type_name();
            let actual_simple = actual.rsplit('.').next().unwrap_or(actual);
            actual_simple == simple
                || actual_simple.trim_end_matches("Adapter") == simple.trim_end_matches("Adapter")
        }
        Value::Str(_) => simple == "String",
        Value::Int(_) => simple == "Int32" || simple == "Int64",
        Value::Double(_) => simple == "Double",
        Value::Bool(_) => simple == "Boolean",
        _ => false,
    }
}
