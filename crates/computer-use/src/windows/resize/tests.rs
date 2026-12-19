use super::*;
use ::windows::{
    core::w,
    Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, DispatchMessageW, PeekMessageW, SetForegroundWindow,
        TranslateMessage, MSG, PM_REMOVE, WS_EX_NOACTIVATE, WS_OVERLAPPEDWINDOW,
    },
};
use skydive_controller::{Controller, Decision, Mode, View};
use std::{
    cell::Cell,
    io::Read,
    process::{Command, Stdio},
    sync::mpsc::sync_channel,
    thread,
};

fn frame() -> Frame {
    Frame {
        visible: Rect {
            x: -1030.,
            y: 110.,
            width: 500.,
            height: 260.,
        },
        outer: RECT {
            left: -1042,
            top: 110,
            right: -518,
            bottom: 382,
        },
        work: RECT {
            left: -1200,
            top: 50,
            right: 0,
            bottom: 790,
        },
        monitor: HMONITOR::default(),
        dpi: 144,
        thread: 3,
        class: [0; 256],
    }
}

#[test]
fn physical_width_accounts_for_borders_and_negative_monitor_origins() {
    let original = frame();
    let wide = original.with_width(580).unwrap();
    assert_eq!(wide.outer.right - wide.outer.left, 604);
    assert_eq!(wide.outer.bottom - wide.outer.top, 272);
    assert_eq!(wide.visible.x, original.visible.x);
    assert_eq!(wide.with_width(500), Some(original.clone()));
    assert_eq!(
        original.with_width(420).unwrap().with_width(500),
        Some(original.clone())
    );
    for width in [0, 280, 499, 500, 501, 581, 2000, u32::MAX] {
        assert!(original.with_width(width).is_none());
    }
    let mut stale = wide.clone();
    stale.thread += 1;
    assert_ne!(stale, wide);
    stale = wide.clone();
    stale.class[0] = 42;
    assert_ne!(stale, wide);
    stale = wide.clone();
    stale.dpi = 96;
    assert_ne!(stale, wide);
    stale = wide.clone();
    stale.outer.top += 1;
    assert!(!stale.supported());
    stale = original;
    stale.work.right = -500;
    assert!(stale.with_width(580).is_none());
}

#[test]
fn reject_maximized_popup_topmost_and_fullscreen_surfaces() {
    let normal = (WS_OVERLAPPEDWINDOW | WS_VISIBLE).0;
    assert!(normal_style(normal, 0));
    for style in [WS_MAXIMIZE, WS_MINIMIZE, WS_CHILD, WS_DISABLED, WS_POPUP] {
        assert!(!normal_style(normal | style.0, 0));
    }
    assert!(!normal_style(normal & !WS_THICKFRAME.0, 0));
    assert!(!normal_style(normal & !WS_CAPTION.0, 0));
    for style in [
        WS_EX_TOPMOST,
        WS_EX_TOOLWINDOW,
        WS_EX_NOACTIVATE,
        WS_EX_LAYERED,
        WS_EX_TRANSPARENT,
    ] {
        assert!(!normal_style(normal, style.0));
    }
    let mut full = frame();
    full.work = RECT {
        left: -1030,
        top: 110,
        right: -530,
        bottom: 370,
    };
    assert!(!full.supported());
}

#[test]
fn wrapping_tick_is_safe_and_future_ticks_fail_closed() {
    assert_eq!(tick_age(0, u32::MAX), Some(1));
    assert_eq!(tick_age(5, u32::MAX - 5), Some(11));
    assert_eq!(tick_age(1, 2), None);
}

#[test]
fn settle_synthetic_stamp_absorbs_delayed_csrss_tick_and_bounds_stalls() {
    // Immediate synchronous kernel update: 0 waits.
    let mut waits = 0;
    assert_eq!(
        settle_synthetic_stamp(1000, 1500, true, || Some(1500), || waits += 1),
        1500
    );
    assert_eq!(waits, 0);

    // Delayed CSRSS update (3 polls still return pre, 4th returns synthetic tick).
    let mut polls = 0;
    let mut waits = 0;
    let post = settle_synthetic_stamp(
        1000,
        1500,
        true,
        || {
            polls += 1;
            if polls < 4 {
                Some(1000)
            } else {
                Some(1516)
            }
        },
        || waits += 1,
    );
    assert_eq!(post, 1516);
    assert_eq!(waits, 3);

    // Same-tick dispatch or failed SendInput never sleeps.
    let mut waits = 0;
    assert_eq!(
        settle_synthetic_stamp(1500, 1500, true, || Some(1500), || waits += 1),
        1500
    );
    assert_eq!(
        settle_synthetic_stamp(1000, 1500, false, || Some(1000), || waits += 1),
        1000
    );
    assert_eq!(waits, 0);

    // UIPI-blocked / stalled SendInput terminates in at most 12 polls.
    let mut waits = 0;
    assert_eq!(
        settle_synthetic_stamp(1000, 1500, true, || Some(1000), || waits += 1),
        1000
    );
    assert_eq!(waits, 12);
}

const FIXTURE: &str = "SKYDIVE_TEST_RESIZE_CHILD";

fn fixture() {
    let _dpi = PhysicalPixels::enter().expect("requires per-monitor DPI support");
    // SAFETY: only two new disposable windows are created. The target opens
    // normally. The test never activates, posts input to, or resizes other apps.
    unsafe {
        let create = |title, x, extra| {
            CreateWindowExW(
                extra,
                w!("STATIC"),
                title,
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                x,
                58,
                448,
                238,
                None,
                None,
                None,
                None,
            )
            .unwrap()
        };
        let decoy = create(w!("Skydive resize decoy"), 120, WS_EX_NOACTIVATE);
        let target = create(w!("Skydive resize target"), 60, Default::default());
        // The test process may request focus once for its own new window.
        // Production never does so. Respect refusal by the desktop manager.
        let _ = SetForegroundWindow(target);
        let (tx, rx) = sync_channel(1);
        thread::spawn(move || {
            let _ = std::io::stdin().read_exact(&mut [0]);
            let _ = tx.send(());
        });
        let deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < deadline && rx.try_recv().is_err() {
            let mut msg = MSG::default();
            while PeekMessageW(&raw mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&raw const msg);
                let _ = DispatchMessageW(&raw const msg);
            }
            thread::sleep(Duration::from_millis(5));
        }
        DestroyWindow(target).unwrap();
        DestroyWindow(decoy).unwrap();
    }
}

fn request(
    window: &WindowInfo,
    width: u32,
    current: impl Fn() -> bool,
) -> Result<Option<u64>, &'static str> {
    let mut controller = Controller::default();
    let view = View {
        window: window.id,
        revision: 1,
        target: 1,
    };
    let op = SemanticAction {
        window: window.clone(),
        op: SemanticOp::Resize { width },
    };
    let ticket = controller.arm_action(1, Mode::Act, view, 1, op).unwrap();
    let permit = controller.authorize(ticket, view).unwrap();
    let readback = execute_semantic(permit, current);
    let outcome = controller.observe(
        1,
        View {
            revision: 2,
            ..view
        },
        readback.unwrap_or(Some(0)),
    );
    if readback == Ok(Some(1)) {
        assert_eq!(outcome, Decision::Verified);
    }
    readback
}

fn test_window(pid: u32, title: &str) -> Option<WindowInfo> {
    crate::list_windows()
        .into_iter()
        .find(|w| w.pid == pid && w.title == title)
}

#[test]
#[ignore = "requires an isolated Windows desktop that allows a new fixture to open in foreground"]
fn native_resize_and_restore() {
    if std::env::var_os(FIXTURE).is_some() {
        fixture();
        return;
    }
    check_fixture(true);
}

#[test]
#[ignore = "isolated Windows runner, reports foreground availability explicitly"]
fn native_resize_probe() {
    check_fixture(false);
}

fn check_fixture(require_foreground: bool) {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "windows::resize::tests::native_resize_and_restore",
        ])
        .env_clear()
        .env("SystemRoot", std::env::var_os("SystemRoot").unwrap())
        .env(FIXTURE, "1")
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let pid = child.id();
    let target = || test_window(pid, "Skydive resize target");
    let decoy = || test_window(pid, "Skydive resize decoy");
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        if target().is_some_and(|w| w.is_focused) && decoy().is_some() {
            break;
        }
        assert!(
            child.try_wait().unwrap().is_none(),
            "Fixture exited before inspection."
        );
        if Instant::now() >= deadline {
            let first = target().expect("Missing target window");
            let other = decoy().expect("Missing decoy window");
            for w in [&first, &other] {
                assert!(!w.is_focused);
                assert_eq!(
                    request(w, w.bounds.width as u32 + 80, || true),
                    Err(CHANGED)
                );
            }
            thread::sleep(Duration::from_millis(150));
            assert_eq!(target(), Some(first));
            assert_eq!(decoy(), Some(other));
            drop(child.stdin.take());
            assert!(child.wait().unwrap().success());
            assert!(
                !require_foreground,
                "No foreground fixture. Width change and restoration remain untested."
            );
            println!("::warning::Foreground unavailable. Verified refusal on both windows. Resize and Undo still need a desktop trial.");
            println!("resize_probe=background_refusal_only");
            return;
        }
        thread::sleep(Duration::from_millis(60));
    }
    thread::sleep(Duration::from_millis(350));
    let before = target().unwrap();
    let other = decoy().unwrap();
    let original = before.bounds.width as u32;
    assert!(physical_input_age_ms().is_some());
    assert!(request(&other, other.bounds.width as u32 + 80, || true).is_err());
    let mut wrong = before.clone();
    wrong.pid = std::process::id();
    assert_eq!(request(&wrong, original + 80, || true), Err(CHANGED));
    let calls = Cell::new(0);
    assert_eq!(
        request(&before, original + 80, || {
            calls.set(calls.get() + 1);
            calls.get() == 1
        }),
        Err(STOPPED)
    );
    assert!(calls.get() >= 2);
    thread::sleep(Duration::from_millis(150));
    assert_eq!(target(), Some(before.clone()));
    assert_eq!(request(&before, original + 80, || true), Ok(Some(1)));
    let widened = target().unwrap();
    assert_eq!(
        widened.bounds,
        Rect {
            width: f64::from(original + 80),
            ..before.bounds
        }
    );
    assert_eq!(request(&before, original + 80, || true), Err(CHANGED));
    assert_eq!(request(&widened, original, || true), Ok(Some(1)));
    assert_eq!(target(), Some(before.clone()));
    assert_eq!(decoy(), Some(other));
    drop(child.stdin.take());
    assert!(child.wait().unwrap().success());
    assert_eq!(request(&before, original + 80, || true), Err(CHANGED));
    println!("resize_probe=foreground_resize_and_restore");
}
