use std::env;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const SOURCE_DIR: &str = "src/ui";

fn main() {
    println!("cargo:rerun-if-env-changed=BLUEPRINT_COMPILER");
    println!("cargo:rerun-if-changed={SOURCE_DIR}");

    let compiler = env::var_os("BLUEPRINT_COMPILER").unwrap_or_else(|| "blueprint-compiler".into());
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR is set"));
    let mut inputs: Vec<PathBuf> = fs::read_dir(SOURCE_DIR)
        .unwrap_or_else(|error| panic!("could not read {SOURCE_DIR}: {error}"))
        .map(|entry| entry.expect("could not read src/ui entry").path())
        .filter(|path| path.extension() == Some(OsStr::new("blp")))
        .collect();

    inputs.sort();

    assert!(!inputs.is_empty(), "no .blp files found in {SOURCE_DIR}");

    for input in inputs {
        compile(&compiler, &input, &out_dir);
    }
}

fn compile(compiler: &OsStr, input: &Path, out_dir: &Path) {
    let output = out_dir.join(
        input
            .with_extension("ui")
            .file_name()
            .expect("blueprint file name"),
    );
    let status = Command::new(compiler)
        .arg("compile")
        .arg(input)
        .arg("--output")
        .arg(&output)
        .status()
        .unwrap_or_else(|error| {
            panic!(
                "could not run `{}`: {error}; install blueprint-compiler or set BLUEPRINT_COMPILER to its path",
                compiler.to_string_lossy()
            )
        });

    assert!(
        status.success(),
        "blueprint-compiler failed for {}",
        input.display()
    );
}
