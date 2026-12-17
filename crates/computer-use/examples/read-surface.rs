//! Diagnostic for a disposable real Chrome profile. Never print window contents.
use skydive_computer_use::{document_excerpt, list_windows};
fn main() {
    let pid: u32 = std::env::args()
        .nth(1)
        .expect("Test process PID")
        .parse()
        .unwrap();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(12);
    loop {
        let wins = list_windows();
        let mut targets = wins
            .iter()
            .filter(|w| w.pid == pid && w.title.starts_with("Skydive isolated excerpt"));
        if let Some(w) = targets.next().filter(|_| targets.next().is_none()) {
            if let Ok(text) = document_excerpt(w) {
                assert!(
                    text.contains("Test units 314") && text.contains("Refunds 17"),
                    "Visible evidence missing"
                );
                assert!(
                    !text.contains("PRIVATE") && !text.contains("DECOY"),
                    "Field or bystander leak"
                );
                if std::env::args().any(|v| v == "--capture") {
                    use skydive_computer_use::{
                        grounding, Desktop, DisplaySurface, Scope, SemanticSurface,
                    };
                    let scope = Scope::from(w);
                    if std::env::args().any(|v| v == "--track") {
                        let mut stream =
                            std::thread::spawn(move || skydive_computer_use::Changes::start(scope))
                                .join()
                                .unwrap()
                                .expect("Scoped stream unavailable");
                        std::thread::sleep(std::time::Duration::from_millis(400));
                        let _ = stream.changed().unwrap();
                        println!("stream_ready");
                        let until = std::time::Instant::now() + std::time::Duration::from_secs(4);
                        loop {
                            if stream.changed().unwrap() {
                                break;
                            }
                            assert!(
                                std::time::Instant::now() < until,
                                "No window change received"
                            );
                            std::thread::sleep(std::time::Duration::from_millis(10));
                        }
                        println!("stream_changed");
                    }
                    let observed = Desktop.snapshot(scope, 1).expect("Observation unavailable");
                    let pixels = std::thread::spawn(move || Desktop.capture_frame(scope))
                        .join()
                        .unwrap()
                        .expect("Capture unavailable");
                    let marks = grounding::badges(&observed);
                    assert!(!marks.is_empty(), "Expected guidance for a sparse page");
                    let bytes = grounding::annotate(pixels, &marks).expect("Image unavailable");
                    use zune_jpeg::{zune_core::bytestream::ZCursor, JpegDecoder};
                    let mut decoder = JpegDecoder::new(ZCursor::new(bytes));
                    let rgb = decoder.decode().unwrap();
                    let (w, h) = decoder.dimensions().unwrap();
                    assert!(w.max(h) <= 1280);
                    println!("scoped_jpeg={w}x{h}");
                    let offset = 3 * ((h / 2) * w + w / 2);
                    let center = &rgb[offset..offset + 3];

                    assert!(
                        center[1] > 160
                            && center[1].saturating_sub(center[0]) > 80
                            && center[1].saturating_sub(center[2]) > 60,
                        "Expected the selected green window, never the red bystander"
                    );
                    println!(
                        "Selected-window JPEG prepared. Reference badge count {}. No image retained.",
                        marks.len()
                    );
                }
                println!("Verified two visible facts, no bystander or form values.");
                return;
            }
        }
        assert!(
            std::time::Instant::now() < end,
            "Isolated window or document text unavailable."
        );
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}
