//! Local interruption detector. It has no transcription or upload path.
//! Start only for a terminal guide/answer with no pending actuator.
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) struct Monitor {
    id: u64,
    alive: Arc<AtomicBool>,
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::Release);
    }
}

impl Session {
    fn may_listen(&self, turn: u64) -> bool {
        self.current(turn)
            && self.voice.reply_turn == Some(turn)
            && !self.execution.issuing
            && self.voice.live.is_none()
            && self.voice.handsfree.is_none()
            && self.execution.assist.is_none()
            && self.execution.in_flight.is_none()
            && self.voice.playback.is_none()
            && self.controller.state() == ControllerState::Idle
            && self.reviews.pending_tool.is_none()
            && self.reviews.copy.is_none()
            && self.execution.window_task.is_none()
    }
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn monitor_reply(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, Runtime>,
    turn: u64,
    enable: bool,
    listen: Option<bool>,
    text: Option<String>,
    lang: Option<String>,
) -> Answer<bool> {
    check_main(&window)?;
    if !enable {
        crate::voice::native_tts_stop();
        let mut s = lock_session(&state);
        if s.voice.playback.as_ref().is_some_and(|m| m.id == turn) {
            s.voice.playback = None;
        }
        return Ok(false);
    }
    if listen == Some(false) {
        {
            let s = lock_session(&state);
            if smoke_requested() || !s.current(turn) {
                return Err("Reply expired.");
            }
        }
        let Some(words) = text.as_deref() else {
            return Ok(false);
        };
        return Ok(crate::voice::native_tts_speak(
            words,
            lang.as_deref().unwrap_or(""),
        ));
    }
    let alive = Arc::new(AtomicBool::new(true));
    {
        let mut s = lock_session(&state);
        if smoke_requested() || !s.may_listen(turn) {
            return Err("Reply expired.");
        }
        s.voice.reply_turn = None;
        s.voice.playback = Some(Monitor {
            id: turn,
            alive: alive.clone(),
        });
    }
    let rt = Arc::clone(&state);
    let (ready, started) = tokio::sync::oneshot::channel();
    tauri::async_runtime::spawn_blocking(move || {
        let deadline = Instant::now() + Duration::from_secs(25);
        let mic = crate::voice::interrupt_monitor(alive.clone(), deadline);
        let mut ok = mic.is_ok() && alive.load(Ordering::Acquire);
        let mut native_spoke = false;
        if ok {
            if let Some(words) = text.as_deref() {
                native_spoke = crate::voice::native_tts_speak(words, lang.as_deref().unwrap_or(""));
                ok = native_spoke;
            }
        }
        if ready.send(ok).is_ok() && ok {
            while alive.load(Ordering::Acquire) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        if native_spoke {
            crate::voice::native_tts_stop();
        }
        alive.store(false, Ordering::Release);
        let _ = app.emit_to("main", "reply:quiet", turn);
        drop(mic);
        let mut s = lock_session(&rt);
        if s.voice.playback.as_ref().is_some_and(|m| m.id == turn) {
            s.voice.playback = None;
        }
    });
    started.await.map_err(|_| "Reply audio stopped.")
}

#[cfg(test)]
#[test]
fn one_playback_grant_cannot_survive_stop_edit_or_an_action() {
    let mut s = Session::new();
    let id = s.begin_turn().unwrap();
    assert!(!s.may_listen(id));
    s.voice.reply_turn = Some(id);
    assert!(s.may_listen(id));
    s.execution.issuing = true;
    assert!(!s.may_listen(id));
    s.execution.issuing = false;
    let alive = Arc::new(AtomicBool::new(true));
    s.voice.playback = Some(Monitor {
        id,
        alive: alive.clone(),
    });
    s.stop_all();
    assert!(!alive.load(Ordering::Acquire));
    assert!(!s.may_listen(id));
    assert!(s.voice.reply_turn.is_none());
}
