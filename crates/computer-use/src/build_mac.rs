//! Build-time bridge for ScreenCaptureKit. No Swift toolchain is used on Windows.
use std::{env, path::Path, process::Command};

fn xcrun(args: &[&str]) -> String {
    let out = Command::new("xcrun")
        .args(args)
        .output()
        .expect("Install Xcode command line tools");
    assert!(
        out.status.success(),
        "xcrun failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout)
        .expect("macOS SDK path")
        .trim()
        .to_owned()
}

pub fn compile() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/macos_capture.swift");
    let out = env::var("OUT_DIR").expect("build output directory");
    let archive = Path::new(&out).join("libskydive_capture.a");
    let compiler = xcrun(&["--find", "swiftc"]);
    let sdk = xcrun(&["--sdk", "macosx", "--show-sdk-path"]);
    let triple = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64-apple-macosx11.0",
        Ok("x86_64") => "x86_64-apple-macosx10.15",
        _ => panic!("Unsupported macOS architecture"),
    };
    let status = Command::new(&compiler)
        .args([
            "-swift-version",
            "5",
            "-parse-as-library",
            "-emit-library",
            "-static",
            "-module-name",
            "SkydiveCapture",
            "-target",
            triple,
            "-sdk",
            &sdk,
        ])
        .arg(&source)
        .arg(source.with_file_name("macos_access.swift"))
        .arg(source.with_file_name("macos_actions.swift"))
        .arg(source.with_file_name("macos_pages.swift"))
        .arg("-o")
        .arg(archive)
        .status()
        .expect("Run swiftc with the macOS 14.2 or newer SDK");
    assert!(
        status.success(),
        "Compiling the macOS window capture bridge failed"
    );
    let toolchain = Path::new(&compiler)
        .parent()
        .and_then(Path::parent)
        .expect("Swift toolchain");
    println!("cargo:rerun-if-changed={}", source.display());
    println!("cargo:rerun-if-changed=src/build_mac.rs");
    println!("cargo:rerun-if-changed=src/macos_access.swift");
    println!("cargo:rerun-if-changed=src/macos_actions.swift");
    println!("cargo:rerun-if-changed=src/macos_pages.swift");
    println!("cargo:rustc-link-search=native={out}");
    println!(
        "cargo:rustc-link-search=native={}",
        toolchain.join("lib/swift/macosx").display()
    );
    println!("cargo:rustc-link-search=native=/usr/lib/swift");
    println!("cargo:rustc-link-lib=static=skydive_capture");
}
