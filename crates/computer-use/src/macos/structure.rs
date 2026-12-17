//! Retry one transient AppKit window-tree read on the same element.
//! Never retry field contents, permission errors, focus commands or writes.
use std::time::{Duration, Instant};

const CANNOT_COMPLETE: i32 = -25204;
const RETRY_BEFORE: Duration = Duration::from_millis(60);

fn structure(key: &str) -> bool {
    matches!(
        key,
        "AXWindows"
            | "AXWindow"
            | "AXFocusedWindow"
            | "AXFocusedUIElement"
            | "AXPosition"
            | "AXSize"
            | "AXRole"
            | "AXSubrole"
            | "AXChildren"
            | "AXRows"
            | "AXVisibleRows"
    )
}

pub(super) fn read<T>(key: &str, copy: impl FnMut() -> Result<T, i32>) -> Result<T, i32> {
    let started = Instant::now();
    bounded(key, copy, || started.elapsed())
}

fn bounded<T>(
    key: &str,
    mut copy: impl FnMut() -> Result<T, i32>,
    elapsed: impl FnOnce() -> Duration,
) -> Result<T, i32> {
    match copy() {
        Err(CANNOT_COMPLETE) if structure(key) && elapsed() < RETRY_BEFORE => copy(),
        result => result,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transient_window_reads_can_recover_once() {
        for key in [
            "AXWindows",
            "AXSize",
            "AXPosition",
            "AXFocusedWindow",
            "AXChildren",
            "AXRole",
        ] {
            let mut calls = 0;
            let result = bounded(
                key,
                || {
                    calls += 1;
                    if calls == 1 {
                        Err(CANNOT_COMPLETE)
                    } else {
                        Ok(42)
                    }
                },
                || Duration::from_millis(45),
            );
            assert_eq!((result, calls), (Ok(42), 2));
        }
        let mut calls = 0;
        let result = bounded(
            "AXWindows",
            || {
                calls += 1;
                Err::<(), _>(CANNOT_COMPLETE)
            },
            || Duration::ZERO,
        );
        assert_eq!((result, calls), (Err(CANNOT_COMPLETE), 2));
    }

    #[test]
    fn no_retry_for_user_data_disclosure_errors_or_expired_reads() {
        for (key, code, elapsed) in [
            ("AXValue", CANNOT_COMPLETE, Duration::ZERO),
            ("AXSelectedText", CANNOT_COMPLETE, Duration::ZERO),
            ("AXTitle", CANNOT_COMPLETE, Duration::ZERO),
            ("AXEnabled", CANNOT_COMPLETE, Duration::ZERO),
            ("AXWindows", -25202, Duration::ZERO),
            ("AXWindows", -25205, Duration::ZERO),
            ("AXWindows", -25211, Duration::ZERO),
            ("AXSize", CANNOT_COMPLETE, RETRY_BEFORE),
        ] {
            let mut calls = 0;
            let result = bounded(
                key,
                || {
                    calls += 1;
                    Err::<(), _>(code)
                },
                || elapsed,
            );
            assert_eq!((result, calls), (Err(code), 1));
        }
        assert_eq!(bounded("AXWindows", || Ok(7), || unreachable!()), Ok(7));
    }
}
