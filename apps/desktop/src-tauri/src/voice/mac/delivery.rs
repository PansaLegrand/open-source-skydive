//! AVAudioEngine may produce many mono 20 ms frames in a single callback.
//! Treat the number of frames and time spent waiting as separate limits.
use super::{AssistGuard, Frame};
use std::sync::{
    atomic::{AtomicBool, AtomicU8, Ordering},
    mpsc::{sync_channel, Receiver, SyncSender, TrySendError},
    Arc,
};
use std::time::{Duration, Instant};

// A 9,001-sample tap at 16 kHz can emit 28 frames plus a carry.
// The 100 ms age limit still applies even when the queue isn't full.
const BURST_FRAMES: usize = 32;
const MAX_WAIT: Duration = Duration::from_millis(100);
const FULL: u8 = 1;
const DISCONNECTED: u8 = 2;
const STALE: u8 = 3;
struct Block {
    enqueued: Instant,
    frame: Frame,
}

pub(super) struct Delivery {
    guard: Option<AssistGuard>,
    cause: AtomicU8,
    first: AtomicBool,
}

impl Delivery {
    pub(super) fn check(&self) -> Result<(), &'static str> {
        match self.cause.load(Ordering::Acquire) {
            FULL => Err("Microphone audio arrived faster than it could be processed. Try again."),
            DISCONNECTED => Err("The microphone delivery worker stopped. Restart listening."),
            STALE => Err("Microphone audio was delayed. Restart listening to use fresh audio."),
            _ => Ok(()),
        }
    }

    pub(super) fn has_audio(&self) -> bool {
        self.first.load(Ordering::Acquire)
    }

    fn active(&self) -> bool {
        let Some((accepting, deadline)) = &self.guard else {
            return true;
        };
        if Instant::now() >= *deadline {
            accepting.store(false, Ordering::Release);
            return false;
        }
        accepting.load(Ordering::Acquire)
    }

    fn revoke(&self, cause: u8) {
        if let Some((accepting, _)) = &self.guard {
            // Invalidate the same lease the host checks before dispatch.
            // No logging, blocking send or decoder work in the tap.
            let _ = self
                .cause
                .compare_exchange(0, cause, Ordering::AcqRel, Ordering::Acquire);
            accepting.store(false, Ordering::Release);
        }
    }

    fn forward(&self, block: Block, send: &impl Fn(Frame)) -> bool {
        if !self.active() {
            return false;
        }
        if self.guard.is_some() && block.enqueued.elapsed() > MAX_WAIT {
            self.revoke(STALE);
            return false;
        }
        self.first.store(true, Ordering::Release);
        send(block.frame);
        true
    }
}

pub(super) struct Queue {
    tx: SyncSender<Block>,
    pub(super) delivery: Arc<Delivery>,
}

impl Queue {
    fn pipe(guard: Option<AssistGuard>) -> (Box<Self>, Receiver<Block>) {
        // Live Guide retains its existing low-latency, lossy transport.
        let (tx, rx) = sync_channel(if guard.is_some() { BURST_FRAMES } else { 5 });
        let delivery = Arc::new(Delivery {
            guard,
            cause: AtomicU8::new(0),
            first: AtomicBool::new(false),
        });
        (Box::new(Self { tx, delivery }), rx)
    }
    pub(super) fn start(
        guard: Option<AssistGuard>,
        live: Arc<AtomicBool>,
        send: impl Fn(Frame) + Send + 'static,
    ) -> Result<Box<Self>, &'static str> {
        let (queue, rx) = Self::pipe(guard);
        if !queue.active() {
            return Err("Stopped.");
        }
        let delivery = queue.delivery.clone();
        std::thread::Builder::new()
            .name("voice-frames".into())
            .spawn(move || {
                while let Ok(block) = rx.recv() {
                    if !live.load(Ordering::Acquire) || !delivery.forward(block, &send) {
                        break;
                    }
                }
            })
            .map_err(|_| "Could not start the microphone delivery worker.")?;
        Ok(queue)
    }
    pub(super) fn active(&self) -> bool {
        self.delivery.active()
    }
    pub(super) fn push(&self, frame: Frame) {
        if !self.active() {
            return;
        }
        match self.tx.try_send(Block {
            frame,
            enqueued: Instant::now(),
        }) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => self.delivery.revoke(FULL),
            Err(TrySendError::Disconnected(_)) => self.delivery.revoke(DISCONNECTED),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guard() -> AssistGuard {
        (
            Arc::new(AtomicBool::new(true)),
            Instant::now() + Duration::from_secs(60),
        )
    }
    #[test]
    fn startup_and_repeated_callback_bursts_arrive_in_order() {
        use std::cell::RefCell;
        let (q, rx) = Queue::pipe(Some(guard()));
        assert!(!q.delivery.has_audio());
        let got = RefCell::new(Vec::new());
        let mut next = 0;
        for n in [28, 5, 6, 5, 5, 6, 5, 6, 10, 9, 13] {
            // Deliberately let the entire callback finish before scheduling
            // the consumer. A five-slot queue would revoke on block six.
            for _ in 0..n {
                q.push([next; 320]);
                next += 1;
            }
            assert!(q.active());
            for block in rx.try_iter() {
                assert!(q.delivery.forward(block, &|f| got.borrow_mut().push(f[0])));
            }
            assert_eq!(*got.borrow(), (0..next).collect::<Vec<_>>());
            assert!(q.delivery.has_audio());
        }
        assert_eq!(q.delivery.check(), Ok(()));
    }
    #[test]
    fn first_overrun_revokes_assist_even_after_backlog_drains() {
        let (q, rx) = Queue::pipe(Some(guard()));
        for _ in 0..BURST_FRAMES {
            q.push([0; 320]);
        }
        assert!(q.active());
        q.push([1; 320]);
        assert!(!q.active());
        assert_eq!(q.delivery.cause.load(Ordering::Acquire), FULL);
        for block in rx.try_iter() {
            assert!(!q.delivery.forward(block, &|_| panic!("retired audio")));
        }
        q.push([2; 320]);
        assert!(rx.try_recv().is_err());
        assert!(q.delivery.check().is_err());
    }
    #[test]
    fn stale_audio_or_a_user_stop_never_reaches_the_decoder() {
        for cancelled in [false, true] {
            let g = guard();
            let (q, rx) = Queue::pipe(Some(g.clone()));
            q.push([0; 320]);
            let mut block = rx.try_recv().unwrap();
            if cancelled {
                g.0.store(false, Ordering::Release);
            } else {
                block.enqueued -= MAX_WAIT + Duration::from_millis(1);
            }
            assert!(!q.delivery.forward(block, &|_| panic!("unexpected audio")));
            assert!(!q.active());
            assert!(!q.delivery.has_audio());
            assert_eq!(q.delivery.check().is_err(), !cancelled);
        }
    }
    #[test]
    fn disconnected_receiver_and_expired_start_revoke_assist() {
        let (q, rx) = Queue::pipe(Some(guard()));
        drop(rx);
        q.push([1; 320]);
        assert!(!q.active());
        assert_eq!(q.delivery.cause.load(Ordering::Acquire), DISCONNECTED);
        let mut g = guard();
        g.1 = Instant::now();
        assert!(Queue::start(Some(g.clone()), Arc::new(AtomicBool::new(true)), |_| {}).is_err());
        assert!(!g.0.load(Ordering::Acquire));
    }
    #[test]
    fn guide_recovers_after_a_full_queue() {
        let (q, rx) = Queue::pipe(None);
        for _ in 0..6 {
            q.push([1; 320]);
        }
        assert_eq!(rx.try_iter().count(), 5);
        q.push([3; 320]);
        assert_eq!(rx.try_recv().unwrap().frame[0], 3);
        assert!(q.active());
    }
}
