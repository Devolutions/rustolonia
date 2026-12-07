//! Resource dictionaries (with merged and theme-variant dictionaries) and
//! resource lookup through the element tree, the application and the theme.

use crate::tree::{NodeId, Ui};
use crate::value::{Bitmap, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

#[derive(Default)]
pub struct ResourceDict {
    pub map: RefCell<HashMap<String, Value>>,
    pub merged: RefCell<Vec<Rc<ResourceDict>>>,
    pub themes: RefCell<HashMap<String, Rc<ResourceDict>>>,
}

impl ResourceDict {
    pub fn new() -> Rc<Self> {
        Rc::new(Self::default())
    }

    pub fn insert(&self, key: impl Into<String>, value: Value) {
        self.map.borrow_mut().insert(key.into(), value);
    }

    pub fn remove(&self, key: &str) -> Option<Value> {
        self.map.borrow_mut().remove(key)
    }

    pub fn get(&self, key: &str, variant: &str) -> Option<Value> {
        if let Some(v) = self.map.borrow().get(key) {
            return Some(v.clone());
        }
        if let Some(theme) = self.themes.borrow().get(variant).or_else(|| {
            // "Default" theme dictionaries apply to every variant.
            None
        }) {
            if let Some(v) = theme.get(key, variant) {
                return Some(v);
            }
        }
        if let Some(theme) = self.themes.borrow().get("Default") {
            if let Some(v) = theme.get(key, variant) {
                return Some(v);
            }
        }
        for merged in self.merged.borrow().iter().rev() {
            if let Some(v) = merged.get(key, variant) {
                return Some(v);
            }
        }
        None
    }

    pub fn is_empty(&self) -> bool {
        self.map.borrow().is_empty()
            && self.merged.borrow().is_empty()
            && self.themes.borrow().is_empty()
    }
}

/// The theme variant in effect for a node (`RequestedThemeVariant` scopes).
pub fn theme_variant(ui: &Ui, id: NodeId) -> Rc<str> {
    let mut cur = Some(id);
    while let Some(c) = cur {
        if let Some(crate::value::Value::Str(v)) =
            ui.get_set_value(c, crate::props::p::REQUESTED_THEME_VARIANT)
        {
            if &*v != "Default" {
                return v;
            }
        }
        cur = ui.inheritance_parent(c);
    }
    ui.theme.variant.clone()
}

/// Looks `key` up from `id` outwards, then in application and theme resources.
pub fn find_resource(ui: &Ui, id: NodeId, key: &str) -> Option<Value> {
    let variant = theme_variant(ui, id);
    let mut cur = Some(id);
    while let Some(c) = cur {
        let Some(node) = ui.try_node(c) else { break };
        if let Some(res) = &node.resources {
            if let Some(v) = res.get(key, &variant) {
                return Some(v);
            }
        }
        if let Some(styles) = &node.styles {
            for style in styles.borrow().items.iter().rev() {
                if let Some(res) = &style.resources {
                    if let Some(v) = res.get(key, &variant) {
                        return Some(v);
                    }
                }
            }
        }
        cur = ui.inheritance_parent(c).or(node.logical_parent);
    }
    find_app_resource(ui, key, &variant)
}

pub fn find_app_resource(ui: &Ui, key: &str, variant: &str) -> Option<Value> {
    if let Some(v) = ui.app_resources.get(key, variant) {
        return Some(v);
    }
    for style in ui.app_styles.borrow().items.iter().rev() {
        if let Some(res) = &style.resources {
            if let Some(v) = res.get(key, variant) {
                return Some(v);
            }
        }
    }
    ui.theme_resources.get(key, variant)
}

thread_local! {
    static ASSET_ROOTS: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
    static IMAGE_CACHE: RefCell<HashMap<String, Rc<Bitmap>>> = RefCell::new(HashMap::new());
}

/// Adds a directory searched for `avares://` and relative asset paths.
pub fn add_asset_root(path: impl Into<PathBuf>) {
    ASSET_ROOTS.with(|r| r.borrow_mut().push(path.into()));
}

pub fn resolve_asset(uri: &str) -> Option<PathBuf> {
    let rel = if let Some(rest) = uri.strip_prefix("avares://") {
        // avares://Assembly/path/to/file
        rest.split_once('/').map(|(_, p)| p).unwrap_or(rest)
    } else if let Some(rest) = uri.strip_prefix("file://") {
        return Some(PathBuf::from(rest.trim_start_matches('/')));
    } else {
        uri.trim_start_matches('/')
    };
    let direct = PathBuf::from(uri);
    if direct.is_absolute() && direct.exists() {
        return Some(direct);
    }
    ASSET_ROOTS.with(|roots| {
        roots
            .borrow()
            .iter()
            .map(|r| r.join(rel))
            .find(|p| p.exists())
    })
}

/// Loads an image from a path, `avares://` URI or `data:` URI (cached).
pub fn load_image(source: &str) -> Option<Rc<Bitmap>> {
    if let Some(cached) = IMAGE_CACHE.with(|c| c.borrow().get(source).cloned()) {
        return Some(cached);
    }
    let bitmap = if let Some(data) = source.strip_prefix("data:") {
        let (_, b64) = data.split_once(";base64,")?;
        use base64::Engine;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(b64.trim())
            .ok()?;
        Bitmap::decode(&bytes)?
    } else {
        let path = resolve_asset(source)?;
        Bitmap::load_path(path.to_str()?)?
    };
    IMAGE_CACHE.with(|c| c.borrow_mut().insert(source.to_string(), bitmap.clone()));
    Some(bitmap)
}
