//! Windows local voice only. A live session owns the input device. There is
//! no background listener, output loopback, file or network sink.
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, SyncSender},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};

type Frame = [i16; 320];
const STOPPED: &str = "Stopped.";
const DEVICE: &str = "Check the Windows input device and allow desktop apps under Microphone privacy settings. You can still type.";
const FORMAT: &str = "Unsupported microphone format. Select a different Windows input device.";
const POLL: Duration = Duration::from_millis(20);

#[derive(Clone)]
struct Guard {
    accepting: Arc<AtomicBool>,
    deadline: Instant,
}

impl Guard {
    fn stop(&self) {
        self.accepting.store(false, Ordering::Release);
    }

    fn check(&self) -> Result<(), &'static str> {
        if Instant::now() >= self.deadline {
            self.stop();
        }
        self.accepting
            .load(Ordering::Acquire)
            .then_some(())
            .ok_or(STOPPED)
    }

    fn offer(&self, tx: &SyncSender<Frame>, frame: Frame) -> bool {
        // A lost block could contain a correction. Revoke the dispatch guard
        // on the audio thread before another pending command can run.
        if self.check().is_err() || tx.try_send(frame).is_err() {
            self.stop();
            return false;
        }
        true
    }

    fn startup<T>(&self, rx: &mpsc::Receiver<T>, start: Instant) -> Result<T, &'static str> {
        loop {
            self.check()?;
            if start.elapsed() >= Duration::from_secs(5) {
                return Err(DEVICE);
            }
            match rx.recv_timeout(POLL) {
                Ok(data) => return Ok(data),
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => return Err(DEVICE),
            }
        }
    }
}

/// Integrate each mono sample over its share of the output sample interval.
/// Integer time units preserve fractional phase between arbitrary WASAPI
/// packets (including 44.1 kHz). Reuse a single 20 ms block on the callback.
struct Mono {
    rate: u32,
    channels: usize,
    phase: u32,
    sum: f64,
    frame: Frame,
    index: usize,
}

impl Mono {
    fn new(rate: u32, channels: u16) -> Result<Self, &'static str> {
        if !(8000..=192000).contains(&rate) || !(1..=32).contains(&channels) {
            return Err(FORMAT);
        }
        Ok(Self {
            rate,
            channels: usize::from(channels),
            phase: 0,
            sum: 0.0,
            frame: [0; 320],
            index: 0,
        })
    }

    fn push<T: Copy>(
        &mut self,
        data: &[T],
        decode: fn(T) -> f64,
        mut send: impl FnMut(Frame) -> bool,
    ) -> bool {
        if !data.len().is_multiple_of(self.channels) {
            return false;
        }
        for channels in data.chunks_exact(self.channels) {
            let sample = channels.iter().copied().map(decode).sum::<f64>() / self.channels as f64;
            if !sample.is_finite() {
                return false;
            }
            let mut remaining = 16_000;
            while remaining != 0 {
                let ticks = remaining.min(self.rate - self.phase);
                self.sum += sample * f64::from(ticks);
                self.phase += ticks;
                remaining -= ticks;
                if self.phase == self.rate {
                    // Float-to-integer casts saturate rather than wrapping.
                    self.frame[self.index] =
                        (self.sum * 32768.0 / f64::from(self.rate)).round() as i16;
                    self.phase = 0;
                    self.sum = 0.0;
                    self.index += 1;
                    if self.index == self.frame.len() {
                        self.index = 0;
                        if !send(self.frame) {
                            return false;
                        }
                    }
                }
            }
        }
        true
    }
}

fn open(guard: &Guard, tx: SyncSender<Frame>) -> Result<cpal::Stream, &'static str> {
    use cpal::SampleFormat;
    guard.check()?;
    let device = cpal::default_host().default_input_device().ok_or(DEVICE)?;
    guard.check()?;
    let input = device.default_input_config().map_err(|_| DEVICE)?;
    let config = input.config();
    let mut mono = Mono::new(config.sample_rate.0, config.channels)?;
    let data_guard = guard.clone();
    let error_guard = guard.clone();
    let on_error = move |_| error_guard.stop();
    guard.check()?;
    // These are the formats exposed by CPAL's Windows WASAPI backend.
    let stream = device
        .build_input_stream_raw(
            &config,
            input.sample_format(),
            move |data, _| {
                if data_guard.check().is_err() {
                    return;
                }
                let send = |frame| data_guard.offer(&tx, frame);
                let ok = match data.sample_format() {
                    SampleFormat::F32 => data
                        .as_slice::<f32>()
                        .is_some_and(|s| mono.push(s, f64::from, send)),
                    SampleFormat::I16 => data
                        .as_slice::<i16>()
                        .is_some_and(|s| mono.push(s, |x| f64::from(x) / 32768.0, send)),
                    SampleFormat::I32 => data
                        .as_slice::<i32>()
                        .is_some_and(|s| mono.push(s, |x| f64::from(x) / 2147483648.0, send)),
                    SampleFormat::I64 => data
                        .as_slice::<i64>()
                        .is_some_and(|s| mono.push(s, |x| x as f64 / 9223372036854775808.0, send)),
                    SampleFormat::U8 => data
                        .as_slice::<u8>()
                        .is_some_and(|s| mono.push(s, |x| (f64::from(x) - 128.0) / 128.0, send)),
                    _ => false,
                };
                if !ok {
                    data_guard.stop();
                }
            },
            on_error,
            None,
        )
        .map_err(|_| DEVICE)?;
    guard.check()?;
    stream.play().map_err(|_| DEVICE)?;
    Ok(stream)
}

pub struct Microphone {
    guard: Guard,
    owner: thread::Thread,
}

impl Microphone {
    pub(super) fn start_guarded(
        guard: Option<(Arc<AtomicBool>, Instant)>,
        send: impl Fn(Frame) + Send + Sync + 'static,
    ) -> Result<Self, &'static str> {
        let (accepting, deadline) = guard.ok_or(STOPPED)?;
        let guard = Guard {
            accepting,
            deadline,
        };
        guard.check()?;
        let (tx, rx) = mpsc::sync_channel(5);
        let (ready, status) = mpsc::sync_channel(1);
        let current = guard.clone();
        // WASAPI device setup and CPAL's blocking stream drop stay off the
        // session thread, separate from the consumer and its possible locks.
        let worker = thread::Builder::new()
            .name("voice-device".into())
            .spawn(move || {
                let _stream = match open(&current, tx) {
                    Ok(stream) => stream,
                    Err(reason) => {
                        let _ = ready.try_send(Err(reason));
                        return;
                    }
                };
                if ready.try_send(Ok(())).is_ok() {
                    while current.check().is_ok() {
                        thread::park_timeout(POLL);
                    }
                }
            })
            .map_err(|_| DEVICE)?;
        let mic = Self {
            guard: guard.clone(),
            owner: worker.thread().clone(),
        };
        // Windows can return from play() before capture has actually begun.
        // Don't show Listening until we receive a complete, guarded frame.
        let start = Instant::now();
        guard.startup(&status, start)??;
        let first = guard.startup(&rx, start)?;
        guard.check()?;
        thread::Builder::new()
            .name("voice-frames".into())
            .spawn(move || {
                let mut frame = first;
                while guard.check().is_ok() {
                    send(frame);
                    let Ok(next) = rx.recv_timeout(Duration::from_secs(2)) else {
                        guard.stop();
                        break;
                    };
                    frame = next;
                }
            })
            .map_err(|_| DEVICE)?;
        Ok(mic)
    }
}

impl Drop for Microphone {
    fn drop(&mut self) {
        self.guard.stop();
        self.owner.unpark();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_second_of_stereo_is_fifty_blocks_without_packet_drift() {
        for rate in [8_000, 16_000, 44_100, 48_000, 96_000] {
            let mut mono = Mono::new(rate, 2).unwrap();
            let stereo = [0.75_f32, -0.25].repeat(rate as usize);
            let mut frames = 0;
            for packet in stereo.chunks(274) {
                assert!(mono.push(packet, f64::from, |frame| {
                    assert_eq!(frame, [8192; 320]);
                    frames += 1;
                    true
                }));
            }
            assert_eq!((frames, mono.index, mono.phase), (50, 0, 0));
        }
    }

    #[test]
    fn downmix_preserves_polarity_and_rejects_invalid_samples() {
        assert!(Mono::new(0, 1).is_err());
        assert!(Mono::new(16_000, 0).is_err());
        let mut stereo = Mono::new(48_000, 2).unwrap();
        assert!(!stereo.push(&[1_f32], f64::from, |_| true));
        assert!(!stereo.push(&[f32::NAN, 0.0], f64::from, |_| true));
        let mut mono = Mono::new(48_000, 1).unwrap();
        let input = [1.0_f32, 0.5, 0.0, -1.0, -1.0, -1.0, 1.0, 1.0, 1.0].repeat(107);
        let mut block = None;
        assert!(mono.push(&input, f64::from, |frame| {
            block = Some(frame);
            true
        }));
        assert_eq!(block.unwrap()[..3], [16384, i16::MIN, i16::MAX]);
    }

    #[test]
    fn cancellation_deadline_and_overrun_revoke_delivery() {
        let accepting = Arc::new(AtomicBool::new(true));
        let mut guard = Guard {
            accepting: accepting.clone(),
            deadline: Instant::now() + Duration::from_secs(30),
        };
        let (tx, rx) = mpsc::sync_channel(1);
        assert!(guard.offer(&tx, [0; 320]));
        assert!(!guard.offer(&tx, [0; 320]));
        assert!(!accepting.load(Ordering::Acquire));
        rx.recv().unwrap();
        assert!(!guard.offer(&tx, [0; 320]));
        accepting.store(true, Ordering::Release);
        guard.deadline = Instant::now();
        assert!(!guard.offer(&tx, [0; 320]));
        assert!(!accepting.load(Ordering::Acquire));
        assert!(rx.try_recv().is_err());
        // Both errors occur before CPAL is touched.
        assert!(Microphone::start_guarded(None, |_| {}).is_err());
        assert!(Microphone::start_guarded(Some((accepting, Instant::now())), |_| {}).is_err());
    }

    #[test]
    fn startup_is_bounded_and_drop_revokes_already_buffered_audio() {
        let guard = Guard {
            accepting: Arc::new(AtomicBool::new(true)),
            deadline: Instant::now() + Duration::from_secs(30),
        };
        let mic = Microphone {
            guard: guard.clone(),
            owner: thread::current(),
        };
        let (tx, rx) = mpsc::sync_channel(1);
        let stale = Instant::now() - Duration::from_secs(6);
        assert_eq!(guard.startup(&rx, stale), Err(DEVICE));
        assert!(guard.offer(&tx, [0; 320]));
        drop(mic);
        assert_eq!(guard.startup(&rx, Instant::now()), Err(STOPPED));
    }
}
