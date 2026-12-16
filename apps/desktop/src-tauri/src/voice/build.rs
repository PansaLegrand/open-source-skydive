//! Included from the desktop's build.rs. Non-macOS targets need no Swift tools.
use std::{env, path::PathBuf, process::Command};

fn xcrun(args: &[&str]) -> String {
    let output = Command::new("xcrun")
        .args(args)
        .output()
        .expect("xcrun is required for macOS builds");
    assert!(
        output.status.success(),
        "xcrun failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .expect("UTF-8 developer tool path")
        .trim()
        .to_string()
}

pub fn compile() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    const SOURCE: &str = "src/voice/Microphone.swift";
    const PANEL: &str = "src/voice/CompactPanel.swift";
    println!("cargo:rerun-if-changed={PANEL}");
    const LOCAL: &str = "src/voice/LocalSpeech.swift";
    println!("cargo:rerun-if-changed={SOURCE}");
    println!("cargo:rerun-if-changed={LOCAL}");
    println!("cargo:rerun-if-changed=src/voice/build.rs");
    println!("cargo:rerun-if-env-changed=MACOSX_DEPLOYMENT_TARGET");
    println!("cargo:rerun-if-env-changed=DEVELOPER_DIR");
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").unwrap().as_str() {
        "aarch64" => "arm64",
        "x86_64" => "x86_64",
        other => panic!("unsupported macOS architecture: {other}"),
    };
    let minimum = env::var("MACOSX_DEPLOYMENT_TARGET").unwrap_or_else(|_| "11.0".to_string());
    let target = format!("{arch}-apple-macosx{minimum}");
    let sdk = xcrun(&["--sdk", "macosx", "--show-sdk-path"]);
    let compiler = PathBuf::from(xcrun(&["--sdk", "macosx", "--find", "swiftc"]));
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    let built = Command::new(&compiler)
        .args([
            "-swift-version",
            "5",
            "-target",
            &target,
            "-sdk",
            &sdk,
            "-parse-as-library",
            "-emit-library",
            "-static",
            "-O",
            "-module-name",
            "SkydiveMicrophone",
            SOURCE,
            LOCAL,
            PANEL,
            "-o",
        ])
        .arg(out.join("libskydive_mic.a"))
        .status()
        .expect("run swiftc");
    assert!(built.success(), "Swift microphone bridge failed to compile");
    let runtime = compiler
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("lib/swift/macosx");
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-search=native={}", runtime.display());
    println!("cargo:rustc-link-search=native={sdk}/usr/lib/swift");
    println!("cargo:rustc-link-lib=static=skydive_mic");
    // Swift actor isolation uses @rpath/libswift_Concurrency.dylib.
    println!("cargo:rustc-link-arg=-Wl,-rpath,/usr/lib/swift");
    for framework in [
        "Foundation",
        "AVFoundation",
        "AVFAudio",
        "Speech",
        "AppKit",
        "Carbon",
    ] {
        println!("cargo:rustc-link-lib=framework={framework}");
    }
}
