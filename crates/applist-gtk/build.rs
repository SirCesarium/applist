use std::env;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const SOURCE_DIR: &str = "src/ui";
const RESOURCE_MANIFEST: &str = "assets/icons.gresource.xml";
const RESOURCE_SOURCE_DIR: &str = "../../data/icons/hicolor";
const RESOURCE_OUTPUT: &str = "applist.gresource";

fn main() {
    println!("cargo:rerun-if-env-changed=BLUEPRINT_COMPILER");
    println!("cargo:rerun-if-changed={SOURCE_DIR}");
    println!("cargo:rerun-if-changed={RESOURCE_MANIFEST}");
    println!("cargo:rerun-if-changed={RESOURCE_SOURCE_DIR}");

    let Some(out_dir) = env::var_os("OUT_DIR") else {
        panic!("OUT_DIR is set");
    };
    let out_dir = PathBuf::from(out_dir);
    compile_resources(&out_dir);

    let compiler = env::var_os("BLUEPRINT_COMPILER").unwrap_or_else(|| "blueprint-compiler".into());
    let mut inputs: Vec<PathBuf> = fs::read_dir(SOURCE_DIR)
        .unwrap_or_else(|error| panic!("could not read {SOURCE_DIR}: {error}"))
        .map(|entry| {
            entry
                .unwrap_or_else(|error| panic!("could not read src/ui entry: {error}"))
                .path()
        })
        .filter(|path| path.extension() == Some(OsStr::new("blp")))
        .collect();

    inputs.sort();

    assert!(!inputs.is_empty(), "no .blp files found in {SOURCE_DIR}");

    for input in inputs {
        compile(&compiler, &input, &out_dir);
    }
}

fn compile_resources(out_dir: &Path) {
    println!("cargo:rerun-if-env-changed=GLIB_COMPILE_RESOURCES");

    let compiler =
        env::var_os("GLIB_COMPILE_RESOURCES").unwrap_or_else(|| "glib-compile-resources".into());
    let output = out_dir.join(RESOURCE_OUTPUT);
    let status = Command::new(compiler)
        .arg("--sourcedir")
        .arg(RESOURCE_SOURCE_DIR)
        .arg("--target")
        .arg(&output)
        .arg(RESOURCE_MANIFEST)
        .status()
        .unwrap_or_else(|error| {
            panic!(
                "could not run `glib-compile-resources`: {error}; install glib2 or set GLIB_COMPILE_RESOURCES to its path"
            )
        });

    assert!(
        status.success(),
        "glib-compile-resources failed for {RESOURCE_MANIFEST}"
    );
}

fn compile(compiler: &OsStr, input: &Path, out_dir: &Path) {
    let Some(file_stem) = input.file_stem() else {
        panic!("blueprint file name");
    };
    let output = out_dir.join(file_stem).with_extension("ui");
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
