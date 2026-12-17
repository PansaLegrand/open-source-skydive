//! Native panel actions and status derived from the current session.
use super::*;

pub(crate) fn panel_stop(app: &AppHandle, rt: &Runtime) {
    let live = {
        let mut s = lock_session(rt);
        let live = s.voice.live.is_some();
        s.stop_all();
        live
    };
    emit_stop(app, StopReason::UserButton);
    if live {
        listening::notify(app, "closed", "Stopped locally.");
    }
}

pub(crate) fn mute_handsfree(app: &AppHandle, rt: &Runtime) {
    let turn = handsfree::mute(rt);
    let _ = app.emit_to(
        "main",
        "handsfree:update",
        serde_json::json!({"phase":"muted","turn":turn,"text":"Local voice muted."}),
    );
}

pub(crate) fn toggle_handsfree(app: &AppHandle, rt: &Runtime, expected: Option<u64>) -> Answer<()> {
    let (turn, active) = {
        let s = lock_session(rt);
        if expected.is_some_and(|id| id != s.execution.active_id) {
            return Err("Request changed. Try again.");
        }
        (s.execution.active_id, s.voice.handsfree.is_some())
    };
    if active {
        mute_handsfree(app, rt);
        return Ok(());
    }
    if let Some(message) = crate::voice::LocalSpeech::unavailable() {
        return Err(message);
    }
    handsfree::start(app, rt, turn).map(|_| ())
}

pub(crate) fn current_turn(rt: &Runtime) -> u64 {
    lock_session(rt).execution.active_id
}

pub(crate) fn panel_status(rt: &Runtime) -> (u8, &'static str, &'static str) {
    let mut s = lock_session(rt);
    let copy_waiting = s.copy_waiting();
    if let Some(live) = s.voice.live.as_ref() {
        return if live.capturing() {
            (2, "Sharing", "Gemini · mic + window")
        } else {
            (1, "Connecting", "Gemini Live")
        };
    }
    if let Some(h) = s.voice.handsfree.as_ref() {
        if h.stopping() {
            return (1, "Stopping microphone", "On device");
        }
        if !h.listening() {
            return (1, "Starting microphone", "On device");
        }
        let detail = if h.transcribing() {
            "Transcribing locally"
        } else if let Some(card) = s.visible_voice() {
            card.hint()
        } else if s.reviews.pending_action.is_some() {
            "On device · Review"
        } else if s.execution.assist.is_some() || s.execution.issuing {
            "On device · Working"
        } else {
            s.voice_activity()
                .map_or("On device", |activity| activity.detail())
        };
        return (2, "Listening", detail);
    }
    if s.private {
        return (1, "Private", "Sharing paused");
    }
    if s.voice.playback.is_some() {
        return (2, "Speaking", "Local mic on");
    }
    if s.execution.issuing {
        return (1, "Checking", "Local action");
    }
    if s.execution.assist.is_some() {
        return (1, "Assisting", "Selected window");
    }
    if s.execution.in_flight.is_some() {
        return (1, "Thinking", "Planner request");
    }
    if s.reviews.search.is_some()
        || s.reviews.blank.is_some()
        || copy_waiting
        || s.reviews.pending_action.is_some()
        || s.reviews.control_review.is_some()
        || s.target.suggestion.is_some()
        || s.reviews.pending_tool.is_some()
        || s.continuation_window().is_some()
    {
        return (3, "Review request", "Click to review");
    }
    if s.controller_status().1.is_some() {
        return (3, "Check outcome", "Click to inspect");
    }
    if !s.target.active_marks.is_empty() {
        return (1, "Guiding", "Selected window");
    }
    if let Some((when, ok)) = s.execution.feedback {
        if when.elapsed() < Duration::from_secs(4) {
            if !ok && s.voice_failure().is_some() {
                return (4, "Listening ended", "Click for details");
            }
            return (4, if ok { "Done" } else { "Paused" }, "Click for details");
        }
    }
    (0, "", "")
}
