use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=src/window.blp");
    println!("cargo:rerun-if-env-changed=BLUEPRINT_COMPILER");

    let compiler = env::var_os("BLUEPRINT_COMPILER").unwrap_or_else(|| "blueprint-compiler".into());
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR is set"));
    let output = out_dir.join("window.ui");
    let status = Command::new(&compiler)
        .args(["compile", "src/window.blp", "--output"])
        .arg(&output)
        .status()
        .unwrap_or_else(|error| {
            panic!(
                "could not run `{}`: {error}; install blueprint-compiler or set BLUEPRINT_COMPILER to its path",
                compiler.to_string_lossy()
            )
        });

    assert!(status.success(), "blueprint-compiler failed");
}
