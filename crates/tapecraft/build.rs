use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=native/documents.m");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        Ok("x86_64") => "x86_64",
        _ => panic!("Unsupported macOS target architecture"),
    };
    let object = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("documents.o");
    let status = Command::new("/usr/bin/clang")
        .args([
            "-fobjc-arc",
            "-Wall",
            "-Wextra",
            "-arch",
            arch,
            "-c",
            "native/documents.m",
            "-o",
        ])
        .arg(&object)
        .status()
        .expect("Apple command line tools required for Finder integration");
    assert!(status.success(), "Cannot build macOS document handler");
    println!("cargo:rustc-link-arg-bin=tapecraft={}", object.display());
    println!("cargo:rustc-link-lib=framework=AppKit");
    println!("cargo:rustc-link-lib=framework=Foundation");
}
