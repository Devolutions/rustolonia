//! The presentation layer the managed `*.Presentation` assemblies used to
//! provide: it finds the app's AXAML views and view-model IR, builds a view's
//! window around a Rust view model, and supplies what the AXAML expects from
//! code: the projected menus and accelerators, the sample converters and the
//! code-behind event handlers.

use crate::com::Foreign;
use crate::convert::with_host_ui;
use crate::vm::{Adapter, Schema};
use rustolonia_core::binding::{MultiConverter, MultiConverterResource};
use rustolonia_core::data::{Command, Converter, DataObject, VecList};
use rustolonia_core::props::{self, p};
use rustolonia_core::tree::{EventArgs, NodeId, RoutedEvent, Ui};
use rustolonia_core::value::{Bitmap, Brush, Color};
use rustolonia_core::xaml::{self, XElement, XamlContext, XamlHooks};
use rustolonia_core::{input, platform, Value};
use serde_json::Value as Json;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::time::Duration;

// ----- locating the presentation ----------------------------------------------------------------

/// The app's presentation: its AXAML documents and view-model schema.
pub struct Presentation {
    pub dir: PathBuf,
    pub schema: Rc<Schema>,
    /// `x:Class` -> AXAML text.
    pub documents: Vec<(Option<String>, PathBuf, String)>,
    pub ctx: Rc<XamlContext>,
    hooks: Rc<Hooks>,
}

thread_local! {
    static PRESENTATION: RefCell<Option<Rc<Presentation>>> = const { RefCell::new(None) };
    /// Window -> the adapter it shows and its menu state.
    static WINDOWS: RefCell<HashMap<NodeId, Rc<WindowState>>> = RefCell::new(HashMap::new());
}

fn read_json(path: &Path) -> Option<Json> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

/// Finds `(presentation dir, view-model IR file)`.
fn locate() -> Result<(PathBuf, PathBuf), String> {
    if let (Ok(dir), Ok(ir)) = (
        std::env::var("RUSTOLONIA_PRESENTATION_DIR"),
        std::env::var("RUSTOLONIA_VIEW_MODEL_IR"),
    ) {
        return Ok((PathBuf::from(dir), PathBuf::from(ir)));
    }
    let mut starts: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(d) = exe.parent() {
            starts.push(d.to_path_buf());
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        starts.push(cwd);
    }
    if let Some(dir) = option_env!("CARGO_MANIFEST_DIR") {
        starts.push(PathBuf::from(dir));
    }
    for start in &starts {
        for dir in start.ancestors() {
            // A packaged app: `presentation/` beside the executable.
            let packaged = dir.join("presentation");
            if packaged.join("view-model.ir.json").is_file() {
                return Ok((packaged.clone(), packaged.join("view-model.ir.json")));
            }
            let manifest = dir.join("avalonia-app.json");
            if let Some(json) = read_json(&manifest) {
                let project = json["presentationProject"].as_str().unwrap_or("");
                let ir = json["viewModelIr"].as_str().unwrap_or("view-model.ir.json");
                let pdir = dir
                    .join(project)
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| dir.to_path_buf());
                return Ok((pdir, dir.join(ir)));
            }
        }
    }
    // The repository's sample presentation, which the managed host bundles
    // for apps that bring none (the `rust_vm_axaml` examples).
    for start in &starts {
        for dir in start.ancestors() {
            let pdir = dir.join("samples").join("RustViewModelSample.Managed");
            let ir = dir
                .join("rust")
                .join("avalonia-sample")
                .join("view-model.ir.json");
            if pdir.is_dir() && ir.is_file() {
                return Ok((pdir, ir));
            }
        }
    }
    Err(
        "no presentation found: set RUSTOLONIA_PRESENTATION_DIR and RUSTOLONIA_VIEW_MODEL_IR, \
         or run from a directory under an app with avalonia-app.json"
            .into(),
    )
}

fn axaml_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let path = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            if !matches!(
                name.as_str(),
                "bin" | "obj" | "Generated" | ".git" | "target"
            ) {
                axaml_files(&path, out);
            }
        } else if name.ends_with(".axaml") {
            out.push(path);
        }
    }
}

fn class_of(text: &str) -> Option<String> {
    let i = text.find("x:Class=\"")? + 9;
    let end = text[i..].find('"')?;
    Some(text[i..i + end].to_string())
}

/// The app's presentation, loaded on first use.
pub fn presentation() -> Result<Rc<Presentation>, String> {
    if let Some(p) = PRESENTATION.with(|p| p.borrow().clone()) {
        return Ok(p);
    }
    let (dir, ir) = locate()?;
    let ir_text =
        std::fs::read_to_string(&ir).map_err(|e| format!("reading {}: {e}", ir.display()))?;
    let schema = Rc::new(Schema::parse(&ir_text)?);
    let mut files = Vec::new();
    axaml_files(&dir, &mut files);
    let mut documents = Vec::new();
    for f in files {
        let text =
            std::fs::read_to_string(&f).map_err(|e| format!("reading {}: {e}", f.display()))?;
        documents.push((class_of(&text), f, text));
    }
    rustolonia_core::resources::add_asset_root(dir.clone());
    let hooks = Rc::new(Hooks {
        schema: schema.clone(),
        context_menus: RefCell::new(Vec::new()),
        converters: RefCell::new(HashMap::new()),
    });
    let ctx = XamlContext::with_base(hooks.clone(), dir.clone());
    for (class, _, text) in &documents {
        if class.is_some() {
            if let Ok(root) = xaml::parse_xml(text) {
                ctx.register_class(root);
            }
        }
    }
    let p = Rc::new(Presentation {
        dir,
        schema,
        documents,
        ctx,
        hooks,
    });
    PRESENTATION.with(|slot| *slot.borrow_mut() = Some(p.clone()));
    Ok(p)
}

// ----- windows -----------------------------------------------------------------------------------

struct WindowState {
    adapter: Rc<Adapter>,
    key_bindings: Vec<u64>,
}

/// Releases every window's adapter (detaching its model) at the end of `run`,
/// while thread-locals are alive.
pub fn shutdown() {
    let windows = WINDOWS.with(|w| std::mem::take(&mut *w.borrow_mut()));
    MENU_ITEMS.with(|m| m.borrow_mut().clear());
    drop(windows);
}

/// The adapter shown by the window containing `node`.
pub fn adapter_of_window(window: NodeId) -> Option<Rc<Adapter>> {
    WINDOWS.with(|w| w.borrow().get(&window).map(|s| s.adapter.clone()))
}

/// Builds the window of view `view_id` around `model`.
pub fn create_window(view_id: i32, model: Foreign) -> Result<NodeId, String> {
    let pres = presentation()?;
    let view = pres
        .schema
        .views
        .iter()
        .find(|v| v.id == view_id)
        .ok_or_else(|| format!("unknown view {view_id}"))?;
    let desc = pres
        .schema
        .models
        .get(&view.model)
        .cloned()
        .ok_or_else(|| format!("unknown model {}", view.model))?;
    let (_, path, text) = pres
        .documents
        .iter()
        .find(|(class, _, _)| class.as_deref() == Some(view.managed_type.as_str()))
        .ok_or_else(|| {
            format!(
                "no AXAML with x:Class=\"{}\" under {}",
                view.managed_type,
                pres.dir.display()
            )
        })?;
    let ctx = XamlContext::with_base(
        pres.hooks.clone(),
        path.parent().unwrap_or(&pres.dir).to_path_buf(),
    );
    for (class, _, text) in &pres.documents {
        if class.is_some() {
            if let Ok(root) = xaml::parse_xml(text) {
                ctx.register_class(root);
            }
        }
    }
    pres.hooks.context_menus.borrow_mut().clear();
    let window = with_host_ui(|ui| -> Result<NodeId, String> {
        let root = xaml::load(ui, &ctx, text)?;
        if ui.kind(root) == rustolonia_core::types::Kind::Window {
            Ok(root)
        } else {
            let w = ui.create("Window");
            ui.set(w, p::CONTENT, Value::Node(root));
            Ok(w)
        }
    })?;
    let adapter = Adapter::new(pres.schema.clone(), desc.clone(), model)?;

    let mut key_bindings = Vec::new();
    with_host_ui(|ui| {
        ui.set(window, p::DATA_CONTEXT, Value::Object(adapter.clone()));
        // Application menus become the window's native menu (rendered by its
        // NativeMenuBar) plus window key bindings for their accelerators.
        let mut top = Vec::new();
        for menu in desc
            .menus
            .iter()
            .filter(|m| m["kind"].as_str() == Some("Application"))
        {
            for item in menu["items"].as_array().into_iter().flatten() {
                if let Some(n) =
                    build_menu_item(ui, &adapter, item, Some((window, &mut key_bindings)))
                {
                    top.push(Value::Node(n));
                }
            }
        }
        if !top.is_empty() {
            ui.set(
                window,
                rustolonia_core::controls::menu::native_menu_prop(),
                Value::List(VecList::from_vec(top)),
            );
        }
        // Context menus the view declared (`<vm:MainViewModelXContextMenu/>`).
        for (node, name) in pres.hooks.context_menus.borrow_mut().drain(..) {
            let Some(menu) = desc.menus.iter().find(|m| {
                m["kind"].as_str() == Some("Context")
                    && format!(
                        "{}{}ContextMenu",
                        desc.name,
                        m["name"].as_str().unwrap_or("")
                    ) == name
            }) else {
                continue;
            };
            let items: Vec<Value> = menu["items"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|i| build_menu_item(ui, &adapter, i, None))
                .map(Value::Node)
                .collect();
            ui.set(node, p::ITEMS, Value::List(VecList::from_vec(items)));
        }
    });
    install_window_behaviors(window, &adapter);
    with_host_ui(|ui| {
        ui.add_handler(
            window,
            "Closed",
            Rc::new(move |_| {
                if let Some(state) = WINDOWS.with(|w| w.borrow_mut().remove(&window)) {
                    for t in &state.key_bindings {
                        input::remove_key_binding(*t);
                    }
                    state.adapter.observers.borrow_mut().clear();
                }
                // Dropping the data context releases the adapter, which detaches the model.
                platform::set_timer(
                    Duration::ZERO,
                    Box::new(move || {
                        let _ = crate::convert::try_with_host_ui(|ui| {
                            if ui.exists(window) {
                                ui.set(window, p::DATA_CONTEXT, Value::Null);
                            }
                        });
                    }),
                );
            }),
        );
    });
    WINDOWS.with(|w| {
        w.borrow_mut().insert(
            window,
            Rc::new(WindowState {
                adapter: adapter.clone(),
                key_bindings,
            }),
        )
    });
    adapter.refresh_observers();
    Ok(window)
}

/// Window-level effects of the model: menu state, theme variant, and the
/// page scroll reset of the PDF viewer.
fn install_window_behaviors(window: NodeId, adapter: &Rc<Adapter>) {
    let theme_prop = adapter.desc.theme_property.clone();
    let last_page: RefCell<Option<Value>> = RefCell::new(None);
    adapter
        .observers
        .borrow_mut()
        .push(Box::new(move |a: &Adapter| {
            let _ = crate::convert::try_with_host_ui(|ui| {
                if !ui.exists(window) {
                    return;
                }
                if let Some(prop) = &theme_prop {
                    let dark = a.property(prop).is_some_and(|v| v.is_truthy());
                    let want = Value::from(if dark { "Dark" } else { "Light" });
                    if !ui.get(window, p::REQUESTED_THEME_VARIANT).same(&want) {
                        ui.set(window, p::REQUESTED_THEME_VARIANT, want);
                    }
                }
                if let Some(page) = a.property("PageImage") {
                    let changed = !last_page.borrow().as_ref().is_some_and(|v| v.same(&page));
                    if changed {
                        *last_page.borrow_mut() = Some(page);
                        if let Some(viewer) = ui.find_name(window, "PageScrollViewer") {
                            ui.set(
                                viewer,
                                props::prop("Offset"),
                                Value::Point(Default::default()),
                            );
                            ui.node_mut(viewer).state.offset = Default::default();
                        }
                    }
                }
                refresh_menus(ui, a);
            });
        }));
}

// ----- menus -------------------------------------------------------------------------------------

thread_local! {
    /// Menu items to refresh from their adapter: (item, adapter, refresh).
    static MENU_ITEMS: RefCell<Vec<(NodeId, Weak<Adapter>, Rc<dyn Fn(&mut Ui, NodeId, &Adapter)>)>> = RefCell::new(Vec::new());
}

fn refresh_menus(ui: &mut Ui, a: &Adapter) {
    let items = MENU_ITEMS.with(|m| {
        let mut m = m.borrow_mut();
        m.retain(|(n, w, _)| ui.exists(*n) && w.strong_count() > 0);
        m.clone()
    });
    for (node, weak, refresh) in items {
        if let Some(owner) = weak.upgrade() {
            if std::ptr::eq(Rc::as_ptr(&owner), a) {
                refresh(ui, node, a);
            }
        }
    }
}

fn execute(adapter: &Weak<Adapter>, command: &str, parameter: Value) {
    let Some(a) = adapter.upgrade() else { return };
    if let Some(c) = a.command(command) {
        if c.can_execute(&parameter) {
            c.execute(parameter);
        }
    }
}

fn on_click(ui: &mut Ui, item: NodeId, action: Rc<dyn Fn()>) {
    ui.add_handler(item, "Click", Rc::new(move |_e: &mut RoutedEvent| action()));
}

fn track(
    item: NodeId,
    adapter: &Rc<Adapter>,
    refresh: impl Fn(&mut Ui, NodeId, &Adapter) + 'static,
) {
    MENU_ITEMS.with(|m| {
        m.borrow_mut()
            .push((item, Rc::downgrade(adapter), Rc::new(refresh)))
    });
}

/// Builds one IR menu item (and its submenu). With `bindings`, accelerators
/// are also installed on the window.
fn build_menu_item(
    ui: &mut Ui,
    adapter: &Rc<Adapter>,
    item: &Json,
    mut bindings: Option<(NodeId, &mut Vec<u64>)>,
) -> Option<NodeId> {
    let kind = item["kind"].as_str().unwrap_or("Command");
    if kind == "Separator" {
        return Some(ui.create("Separator"));
    }
    let node = ui.create("MenuItem");
    ui.set(
        node,
        p::HEADER,
        Value::from(item["header"].as_str().unwrap_or("")),
    );
    let weak = Rc::downgrade(adapter);
    let gesture = item["gesture"].as_str().map(str::to_string);
    if let Some(g) = &gesture {
        ui.set(node, props::prop("InputGesture"), Value::from(g.as_str()));
    }
    let mut action: Option<Rc<dyn Fn()>> = None;
    match kind {
        "Submenu" => {
            let children: Vec<Value> = item["items"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|c| {
                    build_menu_item(
                        ui,
                        adapter,
                        c,
                        bindings.as_mut().map(|(w, v)| (*w, &mut **v)),
                    )
                })
                .map(Value::Node)
                .collect();
            ui.set(node, p::ITEMS, Value::List(VecList::from_vec(children)));
        }
        "RecentFiles" => {
            let recent = adapter.desc.recent.clone().unwrap_or(Json::Null);
            let collection = recent["collection"]
                .as_str()
                .unwrap_or("RecentFiles")
                .to_string();
            let activate = recent["activateCommand"]
                .as_str()
                .unwrap_or("OpenRecentFile")
                .to_string();
            let capacity = recent["capacity"].as_u64().unwrap_or(10) as usize;
            let list = VecList::new();
            ui.set(node, p::ITEMS, Value::List(list.clone()));
            let last: RefCell<Option<Vec<String>>> = RefCell::new(None);
            let owner = weak.clone();
            track(node, adapter, move |ui, _node, a| {
                let paths: Vec<String> = a
                    .collection(&collection)
                    .map(|c| c.to_vec().iter().map(Value::display_string).collect())
                    .unwrap_or_default();
                if last.borrow().as_ref() == Some(&paths) {
                    return;
                }
                *last.borrow_mut() = Some(paths.clone());
                let mut items = Vec::new();
                if paths.is_empty() {
                    let empty = ui.create("MenuItem");
                    ui.set(empty, p::HEADER, Value::from("(no recent files)"));
                    ui.set(empty, p::IS_ENABLED, Value::Bool(false));
                    items.push(Value::Node(empty));
                }
                for (i, path) in paths.into_iter().take(capacity).enumerate() {
                    let entry = ui.create("MenuItem");
                    let label = if i < 9 {
                        format!("_{} {}", i + 1, path)
                    } else {
                        path.clone()
                    };
                    ui.set(entry, p::HEADER, Value::from(label));
                    let weak = owner.clone();
                    let activate = activate.clone();
                    on_click(
                        ui,
                        entry,
                        Rc::new(move || execute(&weak, &activate, Value::from(path.as_str()))),
                    );
                    items.push(Value::Node(entry));
                }
                list.set_all(items);
            });
        }
        "Toggle" => {
            let prop = item["toggleProperty"].as_str().unwrap_or("").to_string();
            ui.set(node, props::prop("ToggleType"), Value::Int(1));
            let w = weak.clone();
            let toggled = prop.clone();
            action = Some(Rc::new(move || {
                if let Some(a) = w.upgrade() {
                    let current = a.property(&toggled).is_some_and(|v| v.is_truthy());
                    a.set(&toggled, Value::Bool(!current));
                }
            }));
            track(node, adapter, move |ui, node, a| {
                let checked = Value::Bool(a.property(&prop).is_some_and(|v| v.is_truthy()));
                if !ui.get(node, p::IS_CHECKED).same(&checked) {
                    ui.set(node, p::IS_CHECKED, checked);
                }
            });
        }
        "Radio" => {
            let prop = item["radioProperty"].as_str().unwrap_or("").to_string();
            let value = item["radioValue"].clone();
            ui.set(node, props::prop("ToggleType"), Value::Int(2));
            let w = weak.clone();
            let (p2, v2) = (prop.clone(), value.clone());
            action = Some(Rc::new(move || {
                if let Some(a) = w.upgrade() {
                    a.set(&p2, json_value(&v2));
                }
            }));
            track(node, adapter, move |ui, node, a| {
                let checked = Value::Bool(a.property(&prop).is_some_and(|v| {
                    v.same(&json_value(&value))
                        || v.display_string() == json_value(&value).display_string()
                }));
                if !ui.get(node, p::IS_CHECKED).same(&checked) {
                    ui.set(node, p::IS_CHECKED, checked);
                }
            });
        }
        _ => {
            let command = item["command"].as_str().unwrap_or("").to_string();
            let w = weak.clone();
            let c2 = command.clone();
            action = Some(Rc::new(move || execute(&w, &c2, Value::Null)));
            track(node, adapter, move |ui, node, a| {
                let enabled = Value::Bool(
                    a.command(&command)
                        .is_some_and(|c| c.can_execute(&Value::Null)),
                );
                if !ui.get(node, p::IS_ENABLED).same(&enabled) {
                    ui.set(node, p::IS_ENABLED, enabled);
                }
            });
        }
    }
    if let Some(action) = action {
        on_click(ui, node, action.clone());
        if let (Some(g), Some((window, tokens))) = (&gesture, bindings.as_mut()) {
            let token = crate::app::next_id() as u64;
            if input::add_key_binding(*window, g, action, token) {
                tokens.push(token);
            }
        }
    }
    Some(node)
}

fn json_value(v: &Json) -> Value {
    match v {
        Json::Bool(b) => Value::Bool(*b),
        Json::Number(n) => n
            .as_i64()
            .map(Value::Int)
            .unwrap_or_else(|| Value::Double(n.as_f64().unwrap_or(0.0))),
        Json::String(s) => Value::from(s.as_str()),
        _ => Value::Null,
    }
}

// ----- XAML hooks: converters, generated context menus, code-behind ----------------------------------

struct Hooks {
    schema: Rc<Schema>,
    /// Generated context menus created during the current load: (node, type name).
    context_menus: RefCell<Vec<(NodeId, String)>>,
    converters: RefCell<HashMap<String, Value>>,
}

struct FnConverter(fn(&Value, &Value) -> Value);
impl Converter for FnConverter {
    fn convert(&self, value: &Value, parameter: &Value) -> Value {
        (self.0)(value, parameter)
    }
}

struct Int64Text;
impl Converter for Int64Text {
    fn convert(&self, value: &Value, _parameter: &Value) -> Value {
        match value {
            Value::Null => Value::from(""),
            v => Value::from(v.display_string()),
        }
    }
    fn convert_back(&self, value: &Value, _parameter: &Value) -> Option<Value> {
        value
            .display_string()
            .trim()
            .parse::<i64>()
            .ok()
            .map(Value::Int)
    }
}

struct RowHighlight;
impl MultiConverter for RowHighlight {
    fn convert(&self, values: &[Value], _parameter: &Value) -> Value {
        let pinned = values
            .first()
            .is_some_and(|v| matches!(v, Value::Bool(true)));
        let high = values
            .get(1)
            .is_some_and(|v| matches!(v, Value::Bool(true)));
        if pinned {
            brush("#1989B4FA")
        } else if high {
            brush("#19F38BA8")
        } else {
            Value::Brush(Brush::solid(Color::TRANSPARENT))
        }
    }
}

fn brush(hex: &str) -> Value {
    Brush::parse(hex).map(Value::Brush).unwrap_or_default()
}

fn usage(v: &Value) -> f64 {
    v.as_f64().unwrap_or(0.0)
}

fn sort_parts<'a>(value: &'a Value, parameter: &'a Value) -> (String, String) {
    (
        value.as_str().unwrap_or("").to_string(),
        parameter.as_str().unwrap_or("").to_string(),
    )
}

/// Decodes standard base64 (padding and whitespace tolerated).
pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    fn val(c: u8) -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        } as u32)
    }
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for &c in text.as_bytes() {
        if c == b'=' {
            break;
        }
        if c.is_ascii_whitespace() {
            continue;
        }
        acc = (acc << 6) | val(c)?;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

fn base64_bitmap(value: &Value, _parameter: &Value) -> Value {
    match value.as_str() {
        Some(s) if !s.is_empty() => base64_decode(s)
            .and_then(|bytes| Bitmap::decode(&bytes))
            .map(Value::Image)
            .unwrap_or(Value::Null),
        _ => Value::Null,
    }
}

/// The converters the sample presentations declare as `local:` types.
fn builtin_converter(name: &str) -> Option<Value> {
    let f: fn(&Value, &Value) -> Value = match name {
        "PngBitmapConverter" | "Base64BitmapConverter" => base64_bitmap,
        "UsageToBrushConverter" => |v, _| {
            let u = usage(v);
            brush(if u > 90.0 {
                "#F38BA8"
            } else if u > 75.0 {
                "#FAB387"
            } else if u > 50.0 {
                "#F9E2AF"
            } else {
                "#89B4FA"
            })
        },
        "SortGlyphConverter" => |v, p| {
            let (sort, field) = sort_parts(v, p);
            Value::from(
                if field.is_empty() || !sort.starts_with(&format!("{field} ")) {
                    "↕"
                } else if sort.contains("Ascending") {
                    "↑"
                } else {
                    "↓"
                },
            )
        },
        "SortGlyphOpacityConverter" => |v, p| {
            let (sort, field) = sort_parts(v, p);
            Value::Double(
                if !field.is_empty() && sort.starts_with(&format!("{field} ")) {
                    1.0
                } else {
                    0.45
                },
            )
        },
        "BoolToAngleConverter" => |v, _| {
            Value::Double(if matches!(v, Value::Bool(true)) {
                45.0
            } else {
                0.0
            })
        },
        "FreezeGlyphConverter" => |v, _| {
            Value::from(if matches!(v, Value::Bool(true)) {
                "\u{E768}"
            } else {
                "\u{E769}"
            })
        },
        "StatusToBrushConverter" => |v, _| {
            brush(
                if v.as_str()
                    .is_some_and(|s| s.eq_ignore_ascii_case("Running"))
                {
                    "#A6E3A1"
                } else {
                    "#CDD6F4"
                },
            )
        },
        "StringEmptyToBoolConverter" => |v, _| Value::Bool(v.as_str().is_none_or(str::is_empty)),
        "PercentLabelToDoubleConverter" => |v, _| {
            Value::Double(
                v.as_str()
                    .unwrap_or("")
                    .trim()
                    .trim_end_matches('%')
                    .parse()
                    .unwrap_or(0.0),
            )
        },
        "Int64TextConverter" => return Some(Value::Converter(Rc::new(Int64Text))),
        "RowHighlightConverter" => {
            return Some(Value::Any(Rc::new(MultiConverterResource(Rc::new(
                RowHighlight,
            )))))
        }
        _ => return None,
    };
    Some(Value::Converter(Rc::new(FnConverter(f))))
}

/// A converter implemented by the Rust app (`IAvnRustValueConverterProvider`).
struct RustConverter {
    id: i32,
}
impl Converter for RustConverter {
    fn convert(&self, value: &Value, parameter: &Value) -> Value {
        crate::app::convert_with_provider(self.id, value, parameter).unwrap_or(Value::Null)
    }
}

impl XamlHooks for Hooks {
    fn create_object(&self, ui: &mut Ui, type_name: &str, _el: &XElement) -> Option<Value> {
        if let Some(v) = self.converters.borrow().get(type_name) {
            return Some(v.clone());
        }
        if let Some(v) = builtin_converter(type_name) {
            self.converters
                .borrow_mut()
                .insert(type_name.to_string(), v.clone());
            return Some(v);
        }
        if let Some((id, ..)) = self
            .schema
            .converters
            .iter()
            .find(|(_, name, ..)| name == type_name || format!("{name}Converter") == type_name)
        {
            return Some(Value::Converter(Rc::new(RustConverter { id: *id })));
        }
        if type_name.ends_with("ContextMenu")
            && self
                .schema
                .models
                .keys()
                .any(|m| type_name.starts_with(m.as_str()))
        {
            let node = ui.create("ContextMenu");
            self.context_menus
                .borrow_mut()
                .push((node, type_name.to_string()));
            return Some(Value::Node(node));
        }
        None
    }

    /// `{x:Static vm:CountToLabelConverter.Instance}`: a generated converter
    /// class forwarding to the app's converter provider.
    fn static_member(&self, name: &str) -> Option<Value> {
        let simple = name.rsplit(':').next().unwrap_or(name);
        let type_name = simple.strip_suffix(".Instance")?;
        let (id, ..) = self
            .schema
            .converters
            .iter()
            .find(|(_, n, ..)| format!("{n}Converter") == type_name || n == type_name)?;
        Some(Value::Converter(Rc::new(RustConverter { id: *id })))
    }

    fn event_handler(&self, ui: &mut Ui, node: NodeId, event: &str, handler: &str) {
        let handler = handler.to_string();
        let target = node;
        ui.add_handler(
            node,
            event,
            Rc::new(move |e: &mut RoutedEvent| {
                let window = crate::convert::try_with_host_ui(|ui| ui.window_of(target)).flatten();
                let Some(window) = window else { return };
                code_behind(window, &handler, e);
            }),
        );
    }
}

/// The sample views' code-behind handlers.
fn code_behind(window: NodeId, handler: &str, e: &mut RoutedEvent) {
    let Some(adapter) = adapter_of_window(window) else {
        return;
    };
    let weak = Rc::downgrade(&adapter);
    let run = |names: &[&str]| {
        for n in names {
            execute(&weak, n, Value::Null);
        }
    };
    match handler {
        "OnCyclePriorityClick" => {
            let next = match adapter
                .property("Priority")
                .and_then(|v| v.as_str().map(str::to_string))
                .as_deref()
            {
                Some("Low") => "Normal",
                Some("Normal") => "High",
                _ => "Low",
            };
            adapter.set("Priority", Value::from(next));
        }
        "OnLeftActivate" => run(&["ActivateLeft"]),
        "OnRightActivate" => run(&["ActivateRight"]),
        "OnLeftGoUp" => run(&["ActivateLeft", "GoUp"]),
        "OnRightGoUp" => run(&["ActivateRight", "GoUp"]),
        "OnLeftDoubleTapped" => run(&["ActivateLeft", "OpenItem"]),
        "OnRightDoubleTapped" => run(&["ActivateRight", "OpenItem"]),
        "OnAppInfoClick" => {
            with_host_ui(|ui| {
                if let Some(overlay) = ui.find_name(window, "AppInfoOverlay") {
                    let visible = ui.get(overlay, p::IS_VISIBLE).is_truthy();
                    ui.set(overlay, p::IS_VISIBLE, Value::Bool(!visible));
                }
            });
        }
        "OnPageWheelChanged" => {
            if adapter.property("IsLoading").is_some_and(|v| v.is_truthy()) {
                return;
            }
            let EventArgs::Pointer(args) = &e.args else {
                return;
            };
            let delta_y = args.delta.y;
            let Some((offset, maximum)) = with_host_ui(|ui| {
                let viewer = ui.find_name(window, "PageScrollViewer")?;
                let st = &ui.node(viewer).state;
                Some((
                    st.offset.y,
                    (st.extent.height - st.viewport.height).max(0.0),
                ))
            }) else {
                return;
            };
            let at_top = offset <= 0.5;
            let at_bottom = offset >= maximum - 0.5;
            let flag = |n: &str| adapter.property(n).is_some_and(|v| v.is_truthy());
            if delta_y > 0.0 && at_top && flag("CanGoPrevious") {
                run(&["PreviousPage"]);
                e.handled = true;
            } else if delta_y < 0.0 && at_bottom && flag("CanGoNext") {
                run(&["NextPage"]);
                e.handled = true;
            }
        }
        other => eprintln!("rustolonia-host: no code-behind for handler {other}"),
    }
}
