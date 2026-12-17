//! Coarse feedback only. Never used for speech segmentation or authorization.
//! A single 20 ms sound must be visible even when the panel polls less often.
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Default)]
pub(super) struct Meter(AtomicU8);

impl Meter {
    pub(super) fn observe(&self, pcm: &[i16; 320]) {
        let mean = pcm.iter().map(|&n| i64::from(n)).sum::<i64>() / 320;
        let power = pcm
            .iter()
            .map(|&n| (i64::from(n) - mean).pow(2))
            .sum::<i64>()
            / 320;
        // Indicate quieter input even if it never crosses the speech gate.
        let band = if power < 30 * 30 {
            0
        } else if power < 600 * 600 {
            1
        } else {
            2
        };
        self.0.fetch_max(band, Ordering::Relaxed);
    }
    pub(super) fn take(&self) -> u8 {
        self.0.swap(0, Ordering::Relaxed)
    }
}

#[test]
fn activity_is_transient_and_does_not_report_dc_as_speech() {
    let meter = Meter::default();
    meter.observe(&[i16::MIN; 320]);
    assert_eq!(meter.take(), 0);
    let wave = |level: i16| std::array::from_fn(|i| if i % 2 == 0 { level } else { -level });
    meter.observe(&wave(150));
    assert_eq!(meter.take(), 1);
    meter.observe(&wave(950));
    meter.observe(&wave(90));
    meter.observe(&[0; 320]);
    assert_eq!(meter.take(), 2);
    assert_eq!(meter.take(), 0);
}
