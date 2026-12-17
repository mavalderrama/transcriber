//! Compiles the Swift half: Apple's Translation and FoundationModels frameworks have no C or Objective-C interface.
use std::{env, path::PathBuf, process::Command};

fn output(command: &mut Command) -> String {
    let out = command.output().expect("the Command Line Tools are installed");
    String::from_utf8(out.stdout).unwrap().trim().into()
}

fn main() {
    println!("cargo:rerun-if-changed=src/bridge.swift");
    println!("cargo:rerun-if-changed=src/title.swift");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return; // only macOS has the framework; elsewhere there is no translation
    }
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let sdk = output(Command::new("xcrun").args(["--sdk", "macosx", "--show-sdk-path"]));
    let status = Command::new("xcrun")
        .args(["swiftc", "-O", "-parse-as-library", "-emit-library", "-static", "-module-name", "TranslateBridge"])
        .args(["-target", "arm64-apple-macosx26.0", "-sdk", &sdk, "src/bridge.swift", "src/title.swift", "-o"])
        .arg(out.join("libtranslate_bridge.a"))
        .status()
        .expect("swiftc runs");
    assert!(status.success(), "the Swift bridge didn't compile");
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=translate_bridge");
    println!("cargo:rustc-link-search=native={sdk}/usr/lib/swift");
    println!("cargo:rustc-link-search=native=/usr/lib/swift");
}
