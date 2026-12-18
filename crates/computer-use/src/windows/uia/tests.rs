use super::*;
use ::windows::{
    core::w,
    Win32::UI::{
        Accessibility::{
            UIA_ComboBoxControlTypeId, UIA_CustomControlTypeId, UIA_DataItemControlTypeId,
            UIA_DocumentControlTypeId, UIA_EditControlTypeId, UIA_TextControlTypeId,
        },
        WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, DispatchMessageW, PeekMessageW, TranslateMessage,
            ES_PASSWORD, HMENU, MSG, PM_REMOVE, WINDOW_STYLE, WS_CHILD, WS_EX_NOACTIVATE,
            WS_EX_TOOLWINDOW, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
        },
    },
};
use std::{
    io::Read,
    process::{Command, Stdio},
    thread,
};

fn sample() -> WindowInfo {
    WindowInfo {
        id: 12,
        pid: 1024,
        bounds: Rect {
            x: -420.,
            y: 18.,
            width: 350.,
            height: 200.,
        },
        title: "Local".into(),
        app_name: "Example".into(),
        is_focused: true,
    }
}

#[test]
fn no_names_from_password_hidden_or_text_subtrees() {
    assert_eq!(
        classify(UIA_ButtonControlTypeId, false, false),
        Some(Kind::Control("Button"))
    );
    assert_eq!(
        classify(UIA_HyperlinkControlTypeId, false, false),
        Some(Kind::Control("Hyperlink"))
    );
    assert_eq!(
        classify(UIA_GroupControlTypeId, false, false),
        Some(Kind::Branch)
    );
    for kind in [
        UIA_ComboBoxControlTypeId,
        UIA_CustomControlTypeId,
        UIA_DataItemControlTypeId,
        UIA_EditControlTypeId,
        UIA_TextControlTypeId,
        UIA_CONTROLTYPE_ID(-1),
    ] {
        assert_eq!(classify(kind, false, false), None);
    }
    assert_eq!(
        classify(UIA_DocumentControlTypeId, false, false),
        Some(Kind::Branch)
    );
    for kind in [
        UIA_ButtonControlTypeId,
        UIA_PaneControlTypeId,
        UIA_DocumentControlTypeId,
    ] {
        assert_eq!(classify(kind, true, false), None);
        assert_eq!(classify(kind, false, true), None);
    }
}

#[test]
fn reject_reused_windows_and_clipped_controls() {
    let w = sample();
    for other in [
        WindowInfo {
            pid: 100,
            ..w.clone()
        },
        WindowInfo {
            id: 99,
            ..w.clone()
        },
        WindowInfo {
            title: "Replaced".into(),
            ..w.clone()
        },
        WindowInfo {
            bounds: Rect {
                x: w.bounds.x + 10.,
                ..w.bounds
            },
            ..w.clone()
        },
    ] {
        assert!(!matches_window(&w, &other));
    }
    assert!(inside(
        w.bounds,
        Rect {
            x: -390.,
            y: 40.,
            width: 90.,
            height: 40.
        }
    ));
    assert!(!inside(
        w.bounds,
        Rect {
            x: -500.,
            y: 40.,
            width: 110.,
            height: 40.
        }
    ));
    assert!(!inside(
        w.bounds,
        Rect {
            x: -110.,
            y: 179.,
            width: 90.,
            height: 40.
        }
    ));
    for invalid in [
        WindowInfo {
            pid: std::process::id(),
            ..w.clone()
        },
        WindowInfo { id: 0, ..w.clone() },
        WindowInfo {
            id: u64::MAX,
            ..w.clone()
        },
    ] {
        assert_eq!(query_elements(&invalid), (vec![], false));
    }
}

const FIXTURE: &str = "SKYDIVE_TEST_UIA_CHILD";

fn fixture() {
    // SAFETY: these are two synthetic, nonactivating windows created and
    // destroyed by this test thread. No messages or actions target other apps.
    unsafe {
        let create = |title, x| {
            CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                w!("STATIC"),
                title,
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                x,
                60,
                320,
                230,
                None,
                None,
                None,
                None,
            )
            .unwrap()
        };
        let target = create(w!("Skydive UIA test"), 50);
        let other = create(w!("Skydive UIA decoy"), 400);
        let add = |parent, class, title, style, y| {
            CreateWindowExW(
                Default::default(),
                class,
                title,
                WS_CHILD | WS_VISIBLE | style,
                12,
                y,
                140,
                26,
                Some(parent),
                Some(HMENU(y as usize as *mut _)),
                None,
                None,
            )
            .unwrap();
        };
        add(target, w!("BUTTON"), w!("Continue"), WINDOW_STYLE(0), 12);
        add(
            target,
            w!("STATIC"),
            w!("Private label"),
            WINDOW_STYLE(0),
            42,
        );
        add(target, w!("EDIT"), w!("Private field"), WINDOW_STYLE(0), 72);
        add(
            target,
            w!("EDIT"),
            w!("Private password"),
            WINDOW_STYLE(ES_PASSWORD as u32),
            102,
        );
        add(other, w!("BUTTON"), w!("Wrong window"), WINDOW_STYLE(0), 12);

        // EOF on the parent pipe ends the fixture even after a failed test.
        let (stop, done) = sync_channel(1);
        thread::spawn(move || {
            let _ = std::io::stdin().read_exact(&mut [0]);
            let _ = stop.send(());
        });
        let expires = Instant::now() + Duration::from_secs(15);
        while Instant::now() < expires && done.try_recv().is_err() {
            let mut msg = MSG::default();
            while PeekMessageW(&raw mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&raw const msg);
                let _ = DispatchMessageW(&raw const msg);
            }
            thread::sleep(Duration::from_millis(5));
        }
        DestroyWindow(other).unwrap();
        DestroyWindow(target).unwrap();
    }
}

#[test]
#[ignore = "requires a Windows desktop, no user interaction or accounts"]
fn native_selected_window() {
    if std::env::var_os(FIXTURE).is_some() {
        fixture();
        return;
    }
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "windows::uia::tests::native_selected_window",
        ])
        .env_clear()
        .env("SystemRoot", std::env::var_os("SystemRoot").unwrap())
        .env(FIXTURE, "1")
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let expires = Instant::now() + Duration::from_secs(10);
    let result = loop {
        let window = crate::list_windows()
            .into_iter()
            .find(|w| w.pid == child.id() && w.title == "Skydive UIA test");
        if let Some(w) = window {
            let (items, available) = query_elements(&w);
            if available && items.iter().any(|i| i.label == "Continue") {
                break Some((w, items));
            }
        }
        if Instant::now() >= expires || child.try_wait().unwrap().is_some() {
            break None;
        }
        thread::sleep(Duration::from_millis(100));
    };
    drop(child.stdin.take());
    assert!(child.wait().unwrap().success());
    let (w, items) = result.expect("No UIA button in the disposable window");
    assert_eq!(items.len(), 1, "unexpected extra controls");
    assert_eq!(items[0].role, "Button");
    assert!(items[0].enabled);
    assert!(items[0].value.is_none());
    assert!(inside(w.bounds, items[0].bounds));
    assert_eq!(
        query_elements(&w),
        (Vec::new(), false),
        "stale UIA snapshot"
    );
}
