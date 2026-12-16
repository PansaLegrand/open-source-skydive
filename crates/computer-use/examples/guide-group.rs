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
    let root = loop {
        if let Some(w) = find()
            .into_iter()
            .find(|w| w.title == "Skydive group root" && w.is_focused)
        {
            if group::snapshot(&w, 1)
                .ok()
                .flatten()
                .is_some_and(|s| s.elements.iter().any(|e| e.label == "Start"))
            {
                break w;
            }
        }
        tick();
    };
    println!("parent=verified");
    writeln!(commands, "sheet").unwrap();
    loop {
        if let Ok(Some(s)) = group::snapshot(&root, 2) {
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
    assert!(group::snapshot(&root, 3).is_err());
    println!("same_pid_sibling=rejected");
    drop(commands);
    assert!(child.wait().unwrap().success());
}
#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("AppKit is required for this diagnostic.");
}
