use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=native");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        Ok("x86_64") => "x86_64",
        _ => panic!("Unsupported macOS target architecture"),
    };
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    for name in ["media", "transport"] {
        let source = PathBuf::from(format!("native/{name}.c"));
        let status = Command::new("/usr/bin/clang")
            .args(["-std=c17", "-Wall", "-Wextra", "-O2", "-arch", arch])
            .arg(concat!(
                "-DTC_APP_VERSION=\"",
                env!("CARGO_PKG_VERSION"),
                "\""
            ))
            .arg(source)
            .args(["-framework", "IOKit", "-framework", "CoreFoundation", "-o"])
            .arg(out.join(name))
            .status()
            .expect("Apple command line tools required for SCSI status");
        assert!(status.success(), "Cannot build macOS {name} helper");
    }
}
