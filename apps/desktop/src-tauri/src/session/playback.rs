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
            && self.reply_turn == Some(turn)
            && !self.issuing
            && self.live.is_none()
            && self.handsfree.is_none()
            && self.assist.is_none()
            && self.in_flight.is_none()
            && self.playback.is_none()
            && self.controller.state() == ControllerState::Idle
            && self.pending_tool.is_none()
            && self.copy.is_none()
            && self.window_task.is_none()
    }
}

#[tauri::command]
pub async fn monitor_reply(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, Runtime>,
    turn: u64,
    enable: bool,
) -> Answer<bool> {
    check_main(&window)?;
    let alive = Arc::new(AtomicBool::new(true));
    {
        let mut s = lock_session(&state);
        if !enable {
            if s.playback.as_ref().is_some_and(|m| m.id == turn) {
                s.playback = None;
            }
            return Ok(false);
        }
        if smoke_requested() || !s.may_listen(turn) {
            return Err("Reply expired.");
        }
        s.reply_turn = None;
        s.playback = Some(Monitor {
            id: turn,
            alive: alive.clone(),
        });
    }
    let rt = Arc::clone(&state);
    let (ready, started) = tokio::sync::oneshot::channel();
    tauri::async_runtime::spawn_blocking(move || {
        let deadline = Instant::now() + Duration::from_secs(25);
        let mic = crate::voice::interrupt_monitor(alive.clone(), deadline);
        if ready
            .send(mic.is_ok() && alive.load(Ordering::Acquire))
            .is_ok()
            && mic.is_ok()
        {
            while alive.load(Ordering::Acquire) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        alive.store(false, Ordering::Release);
        let _ = app.emit_to("main", "reply:quiet", turn);
        drop(mic);
        let mut s = lock_session(&rt);
        if s.playback.as_ref().is_some_and(|m| m.id == turn) {
            s.playback = None;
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
    s.reply_turn = Some(id);
    assert!(s.may_listen(id));
    s.issuing = true;
    assert!(!s.may_listen(id));
    s.issuing = false;
    let alive = Arc::new(AtomicBool::new(true));
    s.playback = Some(Monitor {
        id,
        alive: alive.clone(),
    });
    s.stop_all();
    assert!(!alive.load(Ordering::Acquire));
    assert!(!s.may_listen(id));
    assert!(s.reply_turn.is_none());
}
