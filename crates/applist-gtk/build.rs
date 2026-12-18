use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=src/window.blp");

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR is set"));
    let output = out_dir.join("window.ui");
    let status = Command::new("blueprint-compiler")
        .args(["compile", "src/window.blp", "--output"])
        .arg(&output)
        .status()
        .expect("blueprint-compiler must be installed to build applist-gtk");

    assert!(status.success(), "blueprint-compiler failed");
}
