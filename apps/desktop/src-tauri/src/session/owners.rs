//! One native session lock, distinct owners for invalidation and retention.
//! An issued controller receipt outlives every reset of a proposal or review.
use super::*;

#[derive(Default)]
pub(crate) struct TargetState {
    pub(super) selected_window: Option<Scope>,
    pub(super) candidate: Option<focus::Candidate>,
    pub(super) attached_draft: Option<native::editor::Draft>,
    pub(super) suggestion: Option<focus::Suggestion>,
    pub(super) capture: Option<Arc<vision::Capture>>,
    pub(super) walk_root: Option<Arc<native::group::Walk>>,
    pub(super) region: Option<vision::Region>,
    pub(super) guided: Option<assist::Reference>,
    pub(super) last_observation: Option<WindowObservation>,
    pub(super) last_window_bounds: Option<Rect>,
    pub(super) resource_window: bool,
    pub(super) session_owned_window: bool,
    pub(super) active_marks: Vec<OverlayMark>,
    pub(super) guide_request: Option<(String, Instant)>,
    pub(super) excerpt: Option<excerpt::Preview>,
    pub(super) warm_observation: Option<(Instant, Scope, WindowObservation)>,
}

#[derive(Default)]
pub(crate) struct TurnExecution {
    pub(super) active_id: u64,
    pub(super) next_id: u64,
    pub(super) revision: u64,
    pub(super) issuing: bool,
    pub(super) launch_task: Option<continuation::LaunchTask>,
    pub(super) window_task: Option<window_task::Progress>,
    pub(super) in_flight: Option<(u64, AbortHandle)>,
    pub(super) pi: Option<pi::Waiting>,
    pub(super) agent: Option<pi::Paused>,
    pub(super) goal: pi::goal::Goal,
    pub(super) assist: Option<assist::Run>,
    pub(crate) feedback: Option<(Instant, bool)>,
    // A static device error only, never a transcript or raw OS message.
    pub(super) voice_error: Option<(u64, &'static str)>,
}

#[derive(Default)]
pub(crate) struct VoiceDuplexState {
    pub(crate) live: Option<listening::Running>,
    pub(crate) handsfree: Option<handsfree::Run>,
    pub(super) speech_card: Option<handsfree::Card>,
    pub(super) voice_scope: Option<VoiceScope>,
    pub(super) playback: Option<playback::Monitor>,
    pub(super) reply_turn: Option<u64>,
}

#[derive(Default)]
pub(crate) struct ReviewLedger {
    pub(super) search: Option<search::Pending>,
    pub(super) workspace: Option<workspace::Pending>,
    pub(super) choices: Option<choices::Pending>,
    pub(super) transfer: Option<document::transfer::Pending>,
    pub(super) files: Option<organize::Request>,
    pub(super) file_undo: Option<u64>,
    pub(super) consent: Option<consent::Pending>,
    pub(super) consequential: Option<confirm::PendingConfirmation>,
    pub(super) pending_tool: Option<assist::PendingTool>,
    pub(super) control_review: Option<assist::ControlReview>,
    pub(super) pending_action: Option<(u64, Armed<launcher::Launch>, View, Instant)>,
    pub(super) blank: Option<document::Job>,
    pub(super) copy: Option<copies::Pending>,
    pub(super) image_answer: Option<copies::ImageAnswer>,
    pub(super) undo: Option<assist::Inverse>,
}

impl TargetState {
    pub(super) fn clear_guidance(&mut self) {
        self.active_marks.clear();
        self.region = None;
        self.walk_root = None;
        self.guided = None;
        self.guide_request = None;
        self.excerpt = None;
        self.warm_observation = None;
    }
}
impl VoiceDuplexState {
    pub(super) fn retire_reply(&mut self) {
        self.speech_card = None;
        self.playback = None;
        self.reply_turn = None;
    }
}
impl TurnExecution {
    pub(super) fn abort(&mut self) {
        self.pi = None;
        self.agent = None;
        self.goal = Default::default();
        if let Some((_, handle)) = self.in_flight.take() {
            handle.abort();
        }
        self.launch_task = None;
        self.window_task = None;
        self.feedback = None;
        self.voice_error = None;
    }
}
impl ReviewLedger {
    pub(super) fn retire(&mut self) {
        self.search = None;
        self.workspace = None;
        self.choices = None;
        self.transfer = None;
        self.files = None;
        self.consent = None;
        self.consequential = None;
        self.pending_tool = None;
        self.control_review = None;
        self.pending_action = None;
        self.blank = None;
        self.copy = None;
        self.image_answer = None;
    }
}
