use std::env;
use std::fs;
use std::path::Path;

fn main() {
    let icons_dir = Path::new("assets/icons");
    println!("cargo:rerun-if-changed=assets/icons");
    println!("cargo:rerun-if-changed=assets/icons/icon_map.json");

    let out_dir = env::var("OUT_DIR").expect("OUT_DIR");
    let dest = Path::new(&out_dir).join("generated_icons.rs");

    let map_path = icons_dir.join("icon_map.json");
    let map_json = fs::read_to_string(&map_path).expect("read assets/icons/icon_map.json");

    let mut entries: Vec<(String, String)> = Vec::new();
    if let Ok(rd) = fs::read_dir(icons_dir) {
        for entry in rd.filter_map(|e| e.ok()) {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) == Some("svg") {
                if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                    println!("cargo:rerun-if-changed={}", p.display());
                    let content = fs::read_to_string(&p).unwrap_or_default();
                    entries.push((name.to_string(), content));
                }
            }
        }
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));

    let mut code = String::new();
    code.push_str(&format!("pub const ICON_MAP_JSON: &str = {:?};\n", map_json));
    code.push_str("pub const EMBEDDED_SVGS: &[(&str, &str)] = &[\n");
    for (name, content) in entries {
        code.push_str(&format!("    ({:?}, {:?}),\n", name, content));
    }
    code.push_str("];\n");

    fs::write(dest, code).expect("write generated_icons.rs");
}
