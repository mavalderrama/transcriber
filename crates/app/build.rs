//! Lists what is in `assets`, to build it in: the icons, the themes and the skins.
use std::path::{Path, PathBuf};
use std::{env, fs};

fn files(folder: &Path, out: &mut Vec<PathBuf>) {
    let mut here: Vec<_> = fs::read_dir(folder).unwrap().map(|f| f.unwrap().path()).collect();
    here.sort();
    for path in here {
        if path.is_dir() { files(&path, out) } else { out.push(path) }
    }
}

fn main() {
    let assets = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("assets");
    let mut code = String::new();
    for (name, folder) in [("ICONS", "icons"), ("THEMES", "themes"), ("SKINS", "skins")] {
        println!("cargo:rerun-if-changed=assets/{folder}");
        let mut found = vec![];
        files(&assets.join(folder), &mut found);
        // .DS_Store and the like aren't part of it
        found.retain(|f| !f.file_name().unwrap().to_string_lossy().starts_with('.'));
        let lines: String = found
            .iter()
            // the names always with `/`, as they are asked for, whatever the system's separator
            .map(|f| {
                let name = f.strip_prefix(&assets).unwrap().to_str().unwrap().replace('\\', "/");
                format!("({name:?}, include_bytes!({f:?})),\n")
            })
            .collect();
        code += &format!("pub static {name}: &[(&str, &[u8])] = &[\n{lines}];\n");
    }
    fs::write(Path::new(&env::var("OUT_DIR").unwrap()).join("assets.rs"), code).unwrap();
}
