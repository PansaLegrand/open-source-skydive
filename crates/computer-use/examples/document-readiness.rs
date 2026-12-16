//! Opt-in B10 inspection. No action or activation APIs, file output or prompts.
#[cfg(target_os = "macos")]
fn main() -> Result<(), &'static str> {
    use skydive_computer_use::{capabilities, document_readiness, frontmost_bundle_pid};
    // Allow AppKit to refresh its foreground-application snapshot in this
    // command-line process, which has no desktop event loop of its own.
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFRunLoopDefaultMode: *const std::ffi::c_void;
        fn CFRunLoopRunInMode(mode: *const std::ffi::c_void, seconds: f64, return_after: u8)
            -> i32;
    }
    let mut args = std::env::args_os().skip(1);
    let Some(bundle) = args.next() else {
        println!(
            "Accessibility already available to this process: {}",
            capabilities().accessibility
        );
        println!(
            "To inspect an open editor in a disposable profile, supply its absolute .app path."
        );
        return Ok(());
    };
    let path = std::path::Path::new(&bundle);
    if args.next().is_some()
        || !path.is_absolute()
        || path.extension().is_none_or(|ext| ext != "app")
        || !path.is_dir()
    {
        return Err("Expected one absolute application bundle path.");
    }
    if !capabilities().accessibility {
        return Err("Accessibility unavailable. No access was requested.");
    }
    println!("Bring your disposable editor to the front within 15 seconds. Only structural counts will be printed.");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while frontmost_bundle_pid(path).is_none() {
        if std::time::Instant::now() >= deadline {
            return Err("Editor did not come to the front.");
        }
        // SAFETY: static Core Foundation mode on the main thread.
        unsafe {
            CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.12, 0);
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    println!("{:#?}", document_readiness(path)?);
    println!("No action issued. These counts cannot verify a document.");
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn main() {
    println!("This read-only accessibility diagnostic currently requires macOS.");
}
