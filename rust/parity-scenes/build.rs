//! Compiles every `scenes/*.axaml` with rustolonia-bindgen and writes a scene
//! table, so both cores receive exactly the same COM calls for a scene.

use std::{env, fs, path::PathBuf};

fn main() {
    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let ir_path = manifest.join("../projection.ir.json");
    println!("cargo:rerun-if-changed={}", ir_path.display());
    let ir = fs::read_to_string(&ir_path).expect("read projection.ir.json");
    let scenes_dir = manifest.join("scenes");
    println!("cargo:rerun-if-changed={}", scenes_dir.display());

    let mut files: Vec<PathBuf> = fs::read_dir(&scenes_dir)
        .expect("read scenes/")
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "axaml"))
        .collect();
    files.sort();

    let mut modules = String::new();
    let mut table = String::from("pub const SCENES: &[Scene] = &[\n");
    for path in files {
        println!("cargo:rerun-if-changed={}", path.display());
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let source = fs::read_to_string(&path).unwrap();
        let generated = rustolonia_bindgen::compile_axaml_from_json(&ir, &source)
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        let module = format!("scene_{}", snake(&name));
        modules.push_str(&format!(
            "#[allow(dead_code, unused_imports, clippy::all)]\nmod {module} {{\n{generated}\n}}\n"
        ));
        table.push_str(&format!(
            "    Scene {{ name: {name:?}, build: |scope| {{ let (window, _refs) = {module}::build_{}(); window.build(scope) }} }},\n",
            snake(&name)
        ));
    }
    table.push_str("];\n");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("scenes.rs");
    fs::write(out, format!("{modules}\n{table}")).unwrap();
}

/// The x:Class must equal the file name; bindgen names the builder after it.
fn snake(name: &str) -> String {
    let mut out = String::new();
    for (i, ch) in name.chars().enumerate() {
        if ch.is_ascii_uppercase() {
            if i > 0 {
                out.push('_');
            }
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}
