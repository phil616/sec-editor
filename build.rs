use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=resources/safe-editor.ico");
    println!("cargo:rerun-if-changed=resources/mempad-icon.rc");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu") {
        let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("mempad-icon.o");
        let compiler = if cfg!(windows) {
            "windres"
        } else {
            "x86_64-w64-mingw32-windres"
        };
        let result = Command::new(compiler)
            .args(["-I", "resources", "-i", "resources/mempad-icon.rc", "-o"])
            .arg(&output)
            .status()
            .expect("run windres");
        assert!(result.success(), "compile Mempad icon");
        println!("cargo:rustc-link-arg={}", output.display());
    } else {
        winres::WindowsResource::new()
            .set_icon("resources/safe-editor.ico")
            .compile()
            .expect("embed Mempad icon");
    }
}
