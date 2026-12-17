//! Require a real native parent, separate sheet, and same-PID bystander.
#[cfg(target_os = "macos")]
fn main() {
    use skydive_computer_use::{group, list_windows};
    use std::{
        io::Write,
        process::{Command, Stdio},
        time::{Duration, Instant},
    };
    let mut child = Command::new(std::env::args_os().nth(1).unwrap())
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let pid = child.id();
    let mut commands = child.stdin.take().unwrap();
    let find = || {
        list_windows()
            .into_iter()
            .filter(|w| w.pid == pid)
            .collect::<Vec<_>>()
    };
    let deadline = Instant::now() + Duration::from_secs(15);
    let tick = || {
        assert!(Instant::now() < deadline, "Guide group trial timed out");
        std::thread::sleep(Duration::from_millis(90))
    };
    // Wait for both AppKit windows and a stable, readable root before
    // starting. Never retry a rejected transition once the walk begins.
    let walk = loop {
        let windows = find();
        if let Some(w) = windows
            .iter()
            .find(|w| w.title == "Skydive group root" && w.is_focused)
        {
            if windows.iter().any(|w| w.title == "Settings") {
                if let Ok(candidate) = group::Walk::start(w.clone()) {
                    if candidate
                        .snapshot(1)
                        .ok()
                        .flatten()
                        .is_some_and(|v| v.elements.iter().any(|e| e.label == "Start"))
                    {
                        break candidate;
                    }
                }
            }
        }
        tick();
    };
    let root = &walk.owner;
    println!("parent=verified");
    writeln!(commands, "sheet").unwrap();
    loop {
        if let Ok(Some(s)) = walk.snapshot(2) {
            if s.elements.iter().any(|e| e.label == "Next step") {
                assert_ne!(s.window.bounds, root.bounds);
                assert!(!s.elements.iter().any(|e| e.label == "Bystander"));
                break;
            }
        }
        tick();
    }
    println!("sheet=verified");
    writeln!(commands, "sibling").unwrap();
    while !find()
        .iter()
        .any(|w| w.title == "Skydive group sibling" && w.is_focused)
    {
        tick();
    }
    assert!(walk.snapshot(3).is_err());
    println!("same_pid_sibling=rejected");
    writeln!(commands, "earlier").unwrap();
    while !find().iter().any(|w| w.title == "Settings" && w.is_focused) {
        tick();
    }
    assert!(walk.snapshot(4).is_err());
    println!("preexisting_settings=rejected");
    drop(commands);
    assert!(child.wait().unwrap().success());
}
#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("AppKit is required for this diagnostic.");
}
