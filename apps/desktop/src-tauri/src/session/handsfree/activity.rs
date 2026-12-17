//! Feedback is bound to a listening turn. A level update carries no words,
//! makes no request and never participates in permission decisions.
use super::*;

#[derive(Clone, Copy, Serialize, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Activity {
    Quiet,
    Low,
    Sound,
    Speech,
    Transcribing,
    Unclear,
    Review,
}

impl Activity {
    pub(in crate::session) fn detail(self) -> &'static str {
        match self {
            Self::Quiet => "Speak now",
            Self::Low => "Low input · Speak closer",
            Self::Sound => "Sound detected",
            Self::Speech => "Speech detected",
            Self::Transcribing => "Transcribing locally",
            Self::Unclear => "Unclear · Please repeat",
            Self::Review => "Click to review request",
        }
    }
}

#[derive(Default)]
pub(super) struct MeterState {
    last_sound: Option<(Instant, Activity)>,
    pub(super) unclear: Option<Instant>,
}
impl MeterState {
    fn sample(&mut self, band: u8) {
        let level = match band {
            0 => return,
            1 => Activity::Low,
            _ => Activity::Sound,
        };
        self.last_sound = Some((Instant::now(), level));
    }
    fn recent(&self) -> Activity {
        if self
            .unclear
            .is_some_and(|at| at.elapsed() < Duration::from_secs(3))
        {
            return Activity::Unclear;
        }
        self.last_sound
            .filter(|(at, _)| at.elapsed() < Duration::from_millis(550))
            .map_or(Activity::Quiet, |(_, level)| level)
    }
}

impl Session {
    pub(in crate::session) fn voice_activity(&self) -> Option<Activity> {
        let h = self.voice.handsfree.as_ref()?;
        if !h.current() || !h.listening() {
            return None;
        }
        if self.visible_voice().is_some() {
            return Some(Activity::Review);
        }
        if h.transcribing {
            return Some(Activity::Transcribing);
        }
        if h.pending.is_some() {
            return Some(Activity::Speech);
        }
        Some(h.meter.recent())
    }
}

#[derive(Clone, Copy, Serialize, PartialEq, Eq)]
struct Notice {
    turn: u64,
    activity: Activity,
}

#[derive(Default)]
pub(super) struct Reporter {
    last: Option<Notice>,
    sampled: Option<Instant>,
}

impl Reporter {
    pub(super) fn poll(
        &mut self,
        rt: &Runtime,
        app: &AppHandle,
        signal: &Arc<Signal>,
        mic: &LocalSpeech,
    ) {
        let notice = {
            let mut s = lock_session(rt);
            if !owns(&s, signal) {
                return;
            }
            if self
                .sampled
                .is_none_or(|when| when.elapsed() >= Duration::from_millis(160))
            {
                if let Some(run) = &mut s.voice.handsfree {
                    run.meter.sample(mic.take_level());
                }
                self.sampled = Some(Instant::now());
            }
            let Some(activity) = s.voice_activity() else {
                return;
            };
            Notice {
                turn: s.execution.active_id,
                activity,
            }
        };
        if self.last != Some(notice) {
            self.last = Some(notice);
            let _ = app.emit_to("main", "handsfree:activity", notice);
        }
    }
}

// Developer-only, opt-in metadata. The closed enum is the whole payload.
// Never interpolate a transcript, user-supplied data, labels or device names.
#[derive(Debug, Clone, Copy)]
pub(super) enum Event {
    Ready,
    Speech,
    Preview,
    Decoding,
    Discarded,
    Final,
    Review,
    Accepted,
    Ended,
}
// The diagnostic expires with this one microphone session. No file or
// system logger is opened by the app. Only the developer launch can opt in.
pub(super) fn take_trace() -> bool {
    static CLAIMED: AtomicBool = AtomicBool::new(false);
    cfg!(debug_assertions)
        && std::env::var_os("SKY_VOICE_TRACE").as_deref() == Some(std::ffi::OsStr::new("1"))
        && !CLAIMED.swap(true, Ordering::AcqRel)
}
impl Signal {
    pub(super) fn trace(&self, stage: Event) {
        if self.diagnostics {
            use std::io::Write;
            let _ = writeln!(std::io::stdout().lock(), "skydive_voice={stage:?}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_words_or_device_data_in_activity_notifications() {
        let out = serde_json::to_value(Notice {
            turn: 12,
            activity: Activity::Review,
        })
        .unwrap();
        assert_eq!(out, serde_json::json!({"turn":12,"activity":"review"}));
        let mut meter = MeterState::default();
        assert_eq!(meter.recent(), Activity::Quiet);
        meter.sample(1);
        assert_eq!(meter.recent(), Activity::Low);
        meter.sample(2);
        assert_eq!(meter.recent(), Activity::Sound);
        meter.unclear = Some(Instant::now());
        assert_eq!(meter.recent(), Activity::Unclear);
        meter.unclear = Some(Instant::now() - Duration::from_secs(4));
        meter.last_sound = Some((Instant::now() - Duration::from_secs(1), Activity::Low));
        assert_eq!(meter.recent(), Activity::Quiet);
    }
}
