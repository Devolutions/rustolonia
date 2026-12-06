//! Storage: file and folder pickers (through `rfd`), storage items and
//! file drops.

use crate::app::next_id;
use crate::com::{alloc_str, new_obj, obj_ref, out, read_str, Arg, Foreign, Target};
use rustolonia_core::platform;
use rustolonia_sys::*;
use std::any::Any;
use std::cell::RefCell;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr;
use std::time::Duration;

#[derive(Default, Clone)]
pub struct PickerOptions {
    title: Option<String>,
    allow_multiple: bool,
    suggested_file_name: Option<String>,
    start_location: Option<String>,
    default_extension: Option<String>,
    file_types: Vec<(String, Vec<String>)>,
}

#[derive(Clone)]
pub struct StorageItem {
    pub folder: bool,
    pub path: PathBuf,
}

pub struct ItemList(pub Vec<StorageItem>);

pub fn new_picker_options() -> *mut c_void {
    new_obj(
        "IAvnFilePickerOptions",
        Target::Other(Box::new(RefCell::new(PickerOptions::default()))),
    )
}

pub fn new_item_list(items: Vec<StorageItem>) -> *mut c_void {
    new_obj(
        "IAvnStorageItemList",
        Target::Other(Box::new(ItemList(items))),
    )
}

fn uri_of(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    if text.starts_with('/') {
        format!("file://{text}")
    } else {
        format!("file:///{text}")
    }
}

pub(crate) fn dispatch(iface: &str, data: &dyn Any, member: &str, args: &mut [Arg]) -> i32 {
    unsafe {
        match iface {
            "IAvnFilePickerOptions" => {
                let mut o = data
                    .downcast_ref::<RefCell<PickerOptions>>()
                    .unwrap()
                    .borrow_mut();
                let text = || read_str(args.last().unwrap().str_ptr());
                match member {
                    "set_title" => o.title = text(),
                    "set_allow_multiple" => o.allow_multiple = args[0].i32() != 0,
                    "set_suggested_file_name" => o.suggested_file_name = text(),
                    "set_suggested_start_location" => o.start_location = text(),
                    "set_default_extension" => o.default_extension = text(),
                    "add_file_type" => {
                        o.file_types
                            .push((read_str(args[0].str_ptr()).unwrap_or_default(), Vec::new()));
                        out(args[1].ptr() as *mut i32, o.file_types.len() as i32 - 1);
                    }
                    "add_file_type_pattern" => {
                        let pattern = text().unwrap_or_default();
                        if let Some((_, exts)) = o.file_types.get_mut(args[0].i32().max(0) as usize)
                        {
                            let ext = pattern
                                .trim_start_matches('*')
                                .trim_start_matches('.')
                                .to_string();
                            if !ext.is_empty() && ext != "*" {
                                exts.push(ext);
                            }
                        }
                    }
                    _ => {}
                }
                S_OK
            }
            "IAvnStorageItem" => {
                let item = data.downcast_ref::<StorageItem>().unwrap();
                match member {
                    "get_kind" => out(args[0].ptr() as *mut i32, item.folder as i32),
                    "get_name" => {
                        let name = item
                            .path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        out(args[0].ptr() as *mut *mut u16, alloc_str(&name));
                    }
                    "get_uri" => out(
                        args[0].ptr() as *mut *mut u16,
                        alloc_str(&uri_of(&item.path)),
                    ),
                    "try_get_local_path" => {
                        out(args[0].ptr() as *mut i32, 1);
                        out(
                            args[1].ptr() as *mut *mut u16,
                            alloc_str(&item.path.to_string_lossy()),
                        );
                    }
                    _ => return E_NOTIMPL,
                }
                S_OK
            }
            "IAvnStorageItemList" => {
                let list = data.downcast_ref::<ItemList>().unwrap();
                match member {
                    "get_count" => out(args[0].ptr() as *mut i32, list.0.len() as i32),
                    "get_item" => {
                        let Some(item) = list.0.get(args[0].i32().max(0) as usize) else {
                            return E_INVALIDARG;
                        };
                        out(
                            args[1].ptr() as *mut *mut c_void,
                            new_obj("IAvnStorageItem", Target::Other(Box::new(item.clone()))),
                        );
                    }
                    _ => return E_NOTIMPL,
                }
                S_OK
            }
            _ => E_NOTIMPL,
        }
    }
}

fn complete(completion: &Foreign, op: i64, items: Option<Vec<StorageItem>>) {
    let cancelled = items.is_none();
    let list = new_item_list(items.unwrap_or_default());
    completion.call(
        "complete",
        &[
            Arg::I64(op),
            Arg::I32(S_OK),
            Arg::I32(cancelled as i32),
            Arg::Iface(list, "IAvnStorageItemList"),
            Arg::Str(ptr::null()),
        ],
    );
    unsafe { crate::convert::release_raw(list) };
}

/// Completes a storage operation with no items.
pub fn complete_empty(completion: &Arg, op_arg: &Arg) -> i32 {
    let Some(completion) = (unsafe { Foreign::add_ref(completion.ptr(), "IAvnStorageCompletion") })
    else {
        return E_POINTER;
    };
    let op = next_id();
    unsafe { out(op_arg.ptr() as *mut i64, op) };
    platform::set_timer(
        Duration::ZERO,
        Box::new(move || complete(&completion, op, Some(Vec::new()))),
    );
    S_OK
}

pub fn start_picker(member: &str, args: &mut [Arg]) -> i32 {
    // Mobile and browser pickers belong to the platform's own storage
    // provider, which the Rust host does not drive yet.
    if !cfg!(desktop) {
        crate::set_last_error("File and folder pickers are not available on this platform.");
        return E_NOTIMPL;
    }
    let options = unsafe { obj_ref(args[1].ptr()) }
        .and_then(|o| match &o.target {
            Target::Other(d) => d
                .downcast_ref::<RefCell<PickerOptions>>()
                .map(|o| o.borrow().clone()),
            _ => None,
        })
        .unwrap_or_default();
    let Some(completion) = (unsafe { Foreign::add_ref(args[2].ptr(), "IAvnStorageCompletion") })
    else {
        return E_POINTER;
    };
    let op = next_id();
    unsafe { out(args[3].ptr() as *mut i64, op) };
    let kind = member.to_string();
    platform::set_timer(
        Duration::ZERO,
        Box::new(move || {
            let result = run_dialog(&kind, &options);
            complete(&completion, op, result);
        }),
    );
    S_OK
}

/// Shows the native file or folder dialog `kind` names (desktops only).
#[cfg(desktop)]
fn run_dialog(kind: &str, options: &PickerOptions) -> Option<Vec<StorageItem>> {
    let mut dialog = rfd::FileDialog::new();
    if let Some(t) = &options.title {
        dialog = dialog.set_title(t);
    }
    if let Some(dir) = options
        .start_location
        .as_ref()
        .map(|s| s.trim_start_matches("file:///").to_string())
    {
        dialog = dialog.set_directory(dir);
    }
    if let Some(name) = &options.suggested_file_name {
        dialog = dialog.set_file_name(name);
    }
    for (name, exts) in &options.file_types {
        if !exts.is_empty() {
            dialog = dialog.add_filter(name, exts);
        }
    }
    let file = |p: PathBuf| StorageItem {
        folder: false,
        path: p,
    };
    match kind {
        "start_open_folder_picker" => {
            if options.allow_multiple {
                dialog.pick_folders().map(|v| {
                    v.into_iter()
                        .map(|p| StorageItem {
                            folder: true,
                            path: p,
                        })
                        .collect()
                })
            } else {
                dialog.pick_folder().map(|p| {
                    vec![StorageItem {
                        folder: true,
                        path: p,
                    }]
                })
            }
        }
        "start_save_file_picker" => dialog.save_file().map(|mut p| {
            if p.extension().is_none() {
                if let Some(ext) = &options.default_extension {
                    p.set_extension(ext.trim_start_matches('.'));
                }
            }
            vec![file(p)]
        }),
        _ => {
            if options.allow_multiple {
                dialog
                    .pick_files()
                    .map(|v| v.into_iter().map(file).collect())
            } else {
                dialog.pick_file().map(|p| vec![file(p)])
            }
        }
    }
}

#[cfg(not(desktop))]
fn run_dialog(_kind: &str, _options: &PickerOptions) -> Option<Vec<StorageItem>> {
    None
}

/// Delivers a dropped file to a file-drop handler (enter, then drop).
pub fn deliver_drop(handler: &Foreign, subscription: i64, path: &str) {
    let path = PathBuf::from(path);
    let item = StorageItem {
        folder: path.is_dir(),
        path,
    };
    for kind in [0, 3] {
        let list = new_item_list(vec![item.clone()]);
        handler.call(
            "on_drag_event",
            &[
                Arg::I64(subscription),
                Arg::I32(kind),
                Arg::I32(1),
                Arg::I32(1),
                Arg::Iface(list, "IAvnStorageItemList"),
            ],
        );
        unsafe { crate::convert::release_raw(list) };
    }
}
