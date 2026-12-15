//! Microphone owned by one explicit user-initiated listening session.
//! Start from a blocking worker so a system permission prompt cannot block the UI.

#[cfg(not(target_os = "macos"))]
pub struct Microphone;

#[cfg(not(target_os = "macos"))]
impl Microphone {
    pub fn start(_send: impl Fn([i16; 320]) + Send + Sync + 'static) -> Result<Self, &'static str> {
        Err("Native microphone capture is currently available on macOS only.")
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
    type Sender = SyncSender<Frame>;

    unsafe extern "C" {
        fn skydive_mic_start(
            context: *mut c_void,
            send: extern "C" fn(*mut c_void, *const i16),
            handle: *mut *mut c_void,
        ) -> i32;
        fn skydive_mic_stop(handle: *mut c_void);
    }

    extern "C" fn frame(context: *mut c_void, samples: *const i16) {
        // SAFETY: The Swift sink serializes delivery until invalidation, which
        // waits for callbacks to finish before returning from skydive_mic_stop.
        // Each callback supplies exactly 320 contiguous, aligned Int16 samples.
        unsafe {
            let queue = &*context.cast::<Sender>();
            let _ = queue.try_send(*samples.cast::<Frame>());
        }
    }

    pub struct Microphone {
        handle: NonNull<c_void>,
        // Keep the callback address stable when the session moves between threads.
        _queue: Box<Sender>,
        live: Arc<AtomicBool>,
    }

    // SAFETY: The opaque retained session is never dereferenced in Rust and is
    // stopped exactly once. The Swift tap protects delivery with its own lock.
    unsafe impl Send for Microphone {}

    impl Microphone {
        /// Deliver 16 kHz, mono, signed PCM in 20 ms frames. This is a live,
        /// bounded pipe. Keep send nonblocking and scope it to a session ID.
        pub fn start(send: impl Fn(Frame) + Send + Sync + 'static) -> Result<Self, &'static str> {
            // Never run application code on the audio tap. A full queue drops
            // input rather than blocking device callbacks or accumulating delay.
            let (tx, rx) = sync_channel::<Frame>(5);
            let queue = Box::new(tx);
            let mut raw = std::ptr::null_mut();
            let context = std::ptr::from_ref(queue.as_ref()).cast_mut().cast();
            // SAFETY: The callback context remains allocated until after stop.
            // Failed starts synchronously invalidate any partially installed tap.
            let result = unsafe { skydive_mic_start(context, frame, &mut raw) };
            let Some(handle) = NonNull::new(raw) else {
                return Err(match result {
                    1 => "Use the packaged macOS app with a microphone usage description.",
                    2 => "Start the microphone from a background worker.",
                    3 => "The microphone permission request timed out. Try again.",
                    4 => "Allow microphone access in System Settings → Privacy & Security → Microphone.",
                    5 => "No compatible microphone is available. Check the sound input device.",
                    _ => "Could not start microphone capture.",
                });
            };

            let live = Arc::new(AtomicBool::new(true));
            let microphone = Self {
                handle,
                _queue: queue,
                live: Arc::clone(&live),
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
            // SAFETY: This is the only owner of the retained Swift handle. Stop
            // the tap before dropping the boxed sender. A callback already in
            // the user's handler can finish, so never join while holding its lock.
            unsafe { skydive_mic_stop(self.handle.as_ptr()) };
        }
    }
}
