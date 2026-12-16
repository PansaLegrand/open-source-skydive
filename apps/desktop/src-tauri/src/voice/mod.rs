//! Microphone owned by one explicit user-initiated listening session.
//! Start from a blocking worker so a system permission prompt cannot block the UI.

pub(crate) mod offline;

/// Packaging diagnostic. Never requests audio or starts a desktop session.
pub(crate) fn verify_bundled_model() -> Result<(), &'static str> {
    skydive_local_asr::Decoder::open(|| true).map(drop)
}

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::Microphone;

#[cfg(not(any(target_os = "macos", windows)))]
pub struct Microphone;

#[cfg(not(target_os = "macos"))]
impl Microphone {
    pub fn start(_send: impl Fn([i16; 320]) + Send + Sync + 'static) -> Result<Self, &'static str> {
        Err("Hosted voice and screen sharing currently require macOS.")
    }
}

#[cfg(target_os = "macos")]
pub use mac::Microphone;

#[cfg(target_os = "macos")]
mod mac {
    use std::{
        ffi::c_void,
        ptr::NonNull,
        sync::{
            atomic::{AtomicBool, Ordering},
            mpsc::{sync_channel, SyncSender},
            Arc,
        },
    };

    type Frame = [i16; 320];
    type AssistGuard = (Arc<AtomicBool>, std::time::Instant);

    /// The audio tap must never block. Live Guide can discard a frame.
    /// Assist cannot safely lose a single block of a correction or stop command.
    struct Queue {
        tx: SyncSender<Frame>,
        guard: Option<AssistGuard>,
    }
    impl Queue {
        fn active(&self) -> bool {
            let Some((accepting, deadline)) = &self.guard else {
                return true;
            };
            if std::time::Instant::now() >= *deadline {
                accepting.store(false, Ordering::Release);
                return false;
            }
            accepting.load(Ordering::Acquire)
        }

        fn push(&self, frame: Frame) {
            if !self.active() || self.tx.try_send(frame).is_ok() {
                return;
            }
            if let Some((accepting, _)) = &self.guard {
                // This is the same flag read by the host immediately before
                // dispatch. Do not wait for a second queue or recognizer.
                accepting.store(false, Ordering::Release);
            }
        }
    }

    extern "C" fn active(context: *mut c_void) -> bool {
        // SAFETY: Swift only calls this predicate synchronously during start.
        unsafe { (&*context.cast::<Queue>()).active() }
    }

    unsafe extern "C" {
        fn skydive_mic_start(
            context: *mut c_void,
            send: extern "C" fn(*mut c_void, *const i16),
            active: extern "C" fn(*mut c_void) -> bool,
            handle: *mut *mut c_void,
        ) -> i32;
        fn skydive_mic_stop(handle: *mut c_void);
    }

    extern "C" fn frame(context: *mut c_void, samples: *const i16) {
        // SAFETY: The Swift sink serializes delivery until invalidation, which
        // waits for callbacks to finish before returning from skydive_mic_stop.
        // Each callback supplies exactly 320 contiguous, aligned Int16 samples.
        unsafe {
            let queue = &*context.cast::<Queue>();
            queue.push(*samples.cast::<Frame>());
        }
    }

    struct Device {
        handle: NonNull<c_void>,
        // Keep the callback address stable when the session moves between threads.
        queue: Box<Queue>,
    }

    pub struct Microphone {
        _live_device: Option<Device>,
        owner: Option<std::thread::Thread>,
        live: Arc<AtomicBool>,
    }

    // SAFETY: The opaque retained session is never dereferenced in Rust and is
    // stopped exactly once. The Swift tap protects delivery with its own lock.
    unsafe impl Send for Device {}

    impl Microphone {
        /// Deliver 16 kHz, mono, signed PCM in 20 ms frames. This is a live,
        /// bounded pipe. Keep send nonblocking and scope it to a session ID.
        pub fn start(send: impl Fn(Frame) + Send + Sync + 'static) -> Result<Self, &'static str> {
            Self::start_guarded(None, send)
        }

        pub(super) fn start_guarded(
            guard: Option<AssistGuard>,
            send: impl Fn(Frame) + Send + Sync + 'static,
        ) -> Result<Self, &'static str> {
            let (tx, rx) = sync_channel::<Frame>(5);
            let queue = Box::new(Queue { tx, guard });
            if !queue.active() {
                return Err("Stopped.");
            }
            let mut raw = std::ptr::null_mut();
            let context = std::ptr::from_ref(queue.as_ref()).cast_mut().cast();
            // SAFETY: The callback context remains allocated until after stop.
            // Failed starts synchronously invalidate any partially installed tap.
            let result = unsafe { skydive_mic_start(context, frame, active, &mut raw) };
            let Some(handle) = NonNull::new(raw) else {
                return Err(match result {
                    1 => "Use the packaged macOS app with a microphone usage description.",
                    2 => "Start the microphone from a background worker.",
                    3 => "The microphone permission request timed out. Try again.",
                    4 => "Allow microphone access in System Settings → Privacy & Security → Microphone.",
                    5 => "No compatible microphone is available. Check the sound input device.",
                    7 => "Stopped before microphone startup.",
                    _ => "Could not start microphone capture.",
                });
            };

            let live = Arc::new(AtomicBool::new(true));
            let device = Device { handle, queue };
            // Local capture must close independently of the session loop, which
            // may be blocked on a slow window query. Live owns its separate tap.
            let (owner, direct) = if device.queue.guard.is_some() {
                let active = live.clone();
                let worker = std::thread::Builder::new()
                    .name("voice-device".into())
                    .spawn(move || {
                        while active.load(Ordering::Acquire) && device.queue.active() {
                            std::thread::park_timeout(std::time::Duration::from_millis(10));
                        }
                        active.store(false, Ordering::Release);
                        drop(device);
                    })
                    .map_err(|_| "Could not start the audio device owner.")?;
                (Some(worker.thread().clone()), None)
            } else {
                (None, Some(device))
            };
            let microphone = Self {
                _live_device: direct,
                owner,
                live: live.clone(),
            };
            std::thread::Builder::new()
                .name("voice-frames".into())
                .spawn(move || {
                    while let Ok(data) = rx.recv() {
                        if !live.load(Ordering::Acquire) {
                            break;
                        }
                        send(data);
                    }
                })
                .map_err(|_| "Could not start the microphone delivery worker.")?;
            Ok(microphone)
        }
    }

    impl Drop for Microphone {
        fn drop(&mut self) {
            self.live.store(false, Ordering::Release);
            if let Some(thread) = &self.owner {
                thread.unpark();
            }
        }
    }

    impl Drop for Device {
        fn drop(&mut self) {
            // SAFETY: This is the only owner of the retained Swift handle. Stop
            // the tap before dropping the boxed sender. A callback already in
            // the user's handler can finish, so never join while holding its lock.
            unsafe { skydive_mic_stop(self.handle.as_ptr()) };
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::time::{Duration, Instant};

        #[test]
        fn first_overrun_revokes_assist_even_after_backlog_drains() {
            let (tx, rx) = sync_channel(5);
            let alive = Arc::new(AtomicBool::new(true));
            let queue = Queue {
                tx,
                guard: Some((alive.clone(), Instant::now() + Duration::from_secs(60))),
            };
            for _ in 0..5 {
                queue.push([0; 320]);
            }
            assert!(alive.load(Ordering::Acquire));
            queue.push([1; 320]);
            assert!(!alive.load(Ordering::Acquire));
            assert_eq!(rx.try_iter().count(), 5);
            queue.push([2; 320]);
            assert!(rx.try_recv().is_err());
        }

        #[test]
        fn disconnected_receiver_and_expired_start_revoke_assist() {
            for expired in [true, false] {
                let (tx, rx) = sync_channel(1);
                let alive = Arc::new(AtomicBool::new(true));
                let deadline = if expired {
                    Instant::now()
                } else {
                    Instant::now() + Duration::from_secs(60)
                };
                let queue = Queue {
                    tx,
                    guard: Some((alive.clone(), deadline)),
                };
                if expired {
                    assert!(!queue.active())
                } else {
                    drop(rx);
                    queue.push([1; 320]);
                }
                assert!(!alive.load(Ordering::Acquire));
            }
        }

        #[test]
        fn guide_recovers_after_a_full_queue() {
            let (tx, rx) = sync_channel(1);
            let queue = Queue { tx, guard: None };
            queue.push([1; 320]);
            queue.push([2; 320]);
            assert_eq!(rx.try_recv().unwrap()[0], 1);
            queue.push([3; 320]);
            assert_eq!(rx.try_recv().unwrap()[0], 3);
        }
    }
}

pub(crate) mod local;
pub use local::{CommandEvent, LocalSpeech};

pub(crate) fn interrupt_monitor(
    accepting: std::sync::Arc<std::sync::atomic::AtomicBool>,
    deadline: std::time::Instant,
) -> Result<Microphone, &'static str> {
    #[cfg(any(target_os = "macos", windows))]
    {
        let vad = std::sync::Mutex::new(skydive_realtime_session::AdaptiveVad::default());
        Microphone::start_guarded(Some((accepting.clone(), deadline)), move |pcm| {
            if vad.lock().map_or(true, |mut v| v.observe(&pcm)) {
                accepting.store(false, std::sync::atomic::Ordering::Release);
            }
        })
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = (accepting, deadline);
        Err("Voice unavailable.")
    }
}
