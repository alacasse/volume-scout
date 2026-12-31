use std::{env, fs, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=po/LINGUAS.json");
    println!("cargo:rerun-if-changed=../tools/compile-catalogs.py");
    let inventory: Vec<Language> =
        serde_json::from_slice(&fs::read("po/LINGUAS.json").unwrap()).unwrap();
    let mut seen = std::collections::HashSet::new();
    for language in &inventory {
        let id = &language.id;
        assert!(
            volume_scout_config::valid_language_id(id),
            "Invalid language ID: {id}"
        );
        if id != "en" {
            println!("cargo:rerun-if-changed=po/{id}/panel-rust.po");
        }
        assert!(
            seen.insert(id.to_ascii_lowercase().replace('_', "-")),
            "Duplicate language: {id}"
        );
        assert!(!language.name.trim().is_empty(), "Unnamed language: {id}");
    }
    assert!(
        inventory.iter().any(|item| item.id == "en"),
        "Missing English source"
    );
    let status = Command::new("python3")
        .args(["-I", "-B", "../tools/compile-catalogs.py", "po"])
        .arg(env::var_os("OUT_DIR").unwrap())
        .status()
        .expect("Python 3 is required to compile panel translations");
    assert!(status.success(), "Could not compile panel translations");
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Language {
    id: String,
    name: String,
}
