use std::{env, path::PathBuf, process::Command};

fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    // Share build inputs with the launcher, never its executable or libraries.
    println!("cargo:rerun-if-changed=../panel/po");
    println!("cargo:rerun-if-changed=../tools/compile-catalogs.py");
    let status = Command::new("python3")
        .args([
            "-I",
            "-B",
            "../tools/compile-catalogs.py",
            "ui",
            "../panel/po",
        ])
        .arg(&out)
        .status()
        .expect("Python 3 is required to compile UI translations");
    assert!(status.success(), "Could not compile UI translations");

    println!("cargo:rerun-if-changed=icons.gresource.xml");
    println!("cargo:rerun-if-changed=icons");
    let status = Command::new("glib-compile-resources")
        .arg("--target")
        .arg(out.join("icons.gresource"))
        .arg("icons.gresource.xml")
        .status()
        .expect("glib-compile-resources is required to embed the UI icon");
    assert!(status.success(), "Could not compile UI icons");
}
