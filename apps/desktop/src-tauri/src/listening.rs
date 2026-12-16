//! A bounded, explicitly approved microphone + selected-window connection.
//! A provider can emit words or a transient guide. It never receives an actuator.
use crate::{
    live::{self, Event},
    native::{
        self, Desktop, DisplaySurface, OverlayMark, Rect, Scope, SemanticSurface,
        UserPriorityMonitor,
    },
    overlay,
    session::{check_main, lock_session, Runtime},
    smoke_requested,
    voice::Microphone,
};
use serde::Serialize;
use skydive_realtime_session::{
    frame_digest_changed, now_ms, CursorSample, Frame, FrameDigest, InterruptGate, MediaTimeline,
    VoiceEdge,
};
use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, State, WebviewWindow};
use tokio::task::AbortHandle;

#[derive(Serialize)]
pub struct Status {
    configured: bool,
    supported: bool,
    active: bool,
}
pub struct Running {
    alive: Arc<AtomicBool>,
    handle: live::Handle,
    microphone: Option<Microphone>,
    worker: AbortHandle,
}
impl Running {
    pub(crate) fn capturing(&self) -> bool {
        self.microphone.is_some()
    }
}
impl Drop for Running {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::Release);
        self.handle.stop();
        self.worker.abort();
        self.microphone.take();
    }
}
pub fn notify(app: &AppHandle, kind: &str, text: &str) {
    let _ = app.emit_to(
        "main",
        "live:update",
        serde_json::json!({"kind":kind,"text":text}),
    );
}
#[tauri::command]
pub fn live_status(
    window: WebviewWindow,
    state: State<'_, Runtime>,
) -> Result<Status, &'static str> {
    check_main(&window)?;
    let s = lock_session(&state);
    Ok(Status {
        configured: s.live_config.ready(),
        supported: cfg!(target_os = "macos"),
        active: s.voice.live.is_some(),
    })
}
#[tauri::command]
pub fn stop_live(
    window: WebviewWindow,
    app: AppHandle,
    state: State<'_, Runtime>,
) -> Result<(), &'static str> {
    check_main(&window)?;
    let live = lock_session(&state).voice.live.take();
    drop(live);
    overlay::hide(&app);
    Ok(())
}

#[tauri::command]
pub async fn start_live(
    window: WebviewWindow,
    app: AppHandle,
    state: State<'_, Runtime>,
) -> Result<Status, &'static str> {
    check_main(&window)?;
    if smoke_requested() || !cfg!(target_os = "macos") || !native::capabilities().screen_capture {
        return Err("Live requires a packaged Mac app and scoped capture permission.");
    }
    overlay::hide(&app);
    let mut s = lock_session(&state);
    if s.voice.handsfree.is_some() {
        return Err("Mute local speech before switching to hosted guidance.");
    }
    let scope = s.scope().ok_or("Choose a window before starting Live.")?;
    if !s.live_config.ready() {
        return Err("Live provider is not configured.");
    }
    s.check_live_scope()?;
    let id = s.begin_turn()?;
    let alive = Arc::new(AtomicBool::new(true));
    let (tx, rx) = tokio::sync::mpsc::channel(32);
    let active = alive.clone();
    let grant = Arc::new(Grant::new(scope, alive.clone()));
    let check = grant.clone();
    let handle = live::start(
        s.live_config.clone(),
        move |stamp| check.check(stamp, access),
        move |event| {
            if active.load(Ordering::Acquire) && tx.try_send(event).is_err() {
                active.store(false, Ordering::Release);
            }
        },
    )?;
    let feed = handle.input();
    let runtime = Arc::clone(&state);
    let worker = tokio::spawn(async move {
        let outcome = run(&app, &runtime, grant, feed, rx).await;
        let mut s = lock_session(&runtime);
        if !s.current(id) || s.voice.live.is_none() {
            return;
        }
        s.voice.live.take();
        drop(s);
        overlay::hide(&app);
        match outcome {
            Ok(()) => notify(&app, "closed", "Session ended."),
            Err(m) => notify(&app, "error", m),
        }
    })
    .abort_handle();
    s.voice.live = Some(Running {
        alive,
        handle,
        microphone: None,
        worker,
    });
    Ok(Status {
        configured: true,
        supported: true,
        active: true,
    })
}

#[cfg(target_os = "macos")]
fn access(scope: Scope, bounds: Option<Rect>) -> bool {
    unsafe extern "C" {
        fn skydive_live_access(id: u32, pid: i32, frame: *const f64) -> bool;
    }
    let frame = bounds.map(|b| [b.x, b.y, b.width, b.height]);
    // SAFETY: the bridge reads the four values synchronously and retains nothing.
    unsafe {
        skydive_live_access(
            scope.id as u32,
            scope.pid as i32,
            frame.as_ref().map_or(std::ptr::null(), |f| f.as_ptr()),
        )
    }
}
#[cfg(not(target_os = "macos"))]
fn access(_: Scope, _: Option<Rect>) -> bool {
    false
}

#[derive(Clone, Copy)]
struct Visual {
    stamp: live::Stamp,
    bounds: Rect,
    title: u64,
    digest: Option<FrameDigest>,
    hash: u64,
}
impl Visual {
    fn differs(&self, next: &Self) -> bool {
        self.stamp.generation != next.stamp.generation
            || self.bounds != next.bounds
            || self.title != next.title
            || match (self.digest.as_ref(), next.digest.as_ref()) {
                (Some(prev), Some(new)) => frame_digest_changed(prev, new),
                _ => self.hash != next.hash,
            }
    }
}

// Only successful transport writes establish the comparison baseline.
// Small differences across suppressed captures must accumulate against it.
#[derive(Default)]
struct Scenes {
    eligible: Option<Visual>,
    sent: Option<Visual>,
}
impl Scenes {
    fn observe(&mut self, view: Visual) -> bool {
        if self.eligible.is_some_and(|old| old.differs(&view)) {
            self.eligible = None;
        }
        self.eligible.is_none() || self.sent.is_none_or(|old| old.differs(&view))
    }
    fn acknowledge(&mut self, stamp: live::Stamp) {
        if let Some(sent) = self.eligible.filter(|view| view.stamp == stamp) {
            self.sent = Some(sent);
        }
    }
    fn mark(&self, stamp: live::Stamp) -> Option<Visual> {
        self.sent
            .filter(|sent| sent.stamp == stamp && self.eligible.is_some_and(|v| v.stamp == stamp))
    }
}

struct Grant {
    scope: Scope,
    alive: Arc<AtomicBool>,
    timeline: Mutex<MediaTimeline>,
    gate: InterruptGate,
    scenes: Mutex<Scenes>,
}
impl Grant {
    fn new(scope: Scope, alive: Arc<AtomicBool>) -> Self {
        let timeline = MediaTimeline::new(1);
        Self {
            scope,
            alive,
            gate: timeline.gate.clone(),
            timeline: Mutex::new(timeline),
            scenes: Mutex::default(),
        }
    }
    fn scenes(&self) -> std::sync::MutexGuard<'_, Scenes> {
        self.scenes.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn current(&self, stamp: live::Stamp) -> Option<Visual> {
        self.scenes()
            .eligible
            .filter(|view| view.stamp == stamp && self.gate.generation() == stamp.generation)
    }
    fn check(
        &self,
        stamp: Option<live::Stamp>,
        permission: impl FnOnce(Scope, Option<Rect>) -> bool,
    ) -> Result<bool, &'static str> {
        if !self.alive.load(Ordering::Acquire) {
            return Err("Live ended.");
        }
        let bounds = if let Some(stamp) = stamp {
            let Some(view) = self.current(stamp) else {
                return Ok(false);
            };
            Some(view.bounds)
        } else {
            None
        };
        if !permission(self.scope, bounds) {
            return Err("Live sharing stopped. The target or media access is unavailable.");
        }
        Ok(self.alive.load(Ordering::Acquire) && stamp.is_none_or(|s| self.current(s).is_some()))
    }
}

fn contains(bounds: Rect, x: f64, y: f64) -> bool {
    x >= bounds.x && x < bounds.x + bounds.width && y >= bounds.y && y < bounds.y + bounds.height
}

fn pointer_at(timeline: &MediaTimeline, onset: u64) -> Option<CursorSample> {
    timeline
        .cursor_at(onset)
        .filter(|point| onset - point.at_ms <= 100)
}

async fn run(
    app: &AppHandle,
    rt: &Runtime,
    grant: Arc<Grant>,
    feed: live::Input,
    mut rx: tokio::sync::mpsc::Receiver<Event>,
) -> Result<(), &'static str> {
    notify(app, "connecting", "");
    if !matches!(rx.recv().await, Some(Event::Ready)) {
        return Err("Live setup failed. Check model, endpoint and account.");
    }
    let scope = grant.scope;
    let running = grant.clone();
    Desktop.resolve_window(scope)?;
    if !grant.alive.load(Ordering::Acquire) {
        return Ok(());
    }
    let audio = feed.clone();
    let speech_onset_ms = Arc::new(AtomicU64::new(0));
    let interrupt = speech_onset_ms.clone();
    let mic = tauri::async_runtime::spawn_blocking(move || {
        Microphone::start(move |pcm| {
            if !running.alive.load(Ordering::Acquire) {
                return;
            }
            let at = now_ms();
            let edge = running
                .timeline
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push_audio(at, pcm);
            if edge == Some(VoiceEdge::Started) {
                interrupt.store(at.saturating_add(1), Ordering::Release);
            }
            let mut bytes = [0u8; 640];
            for (sample, target) in pcm.iter().zip(bytes.as_chunks_mut::<2>().0.iter_mut()) {
                target.copy_from_slice(&sample.to_le_bytes());
            }
            audio.audio(&bytes);
        })
    })
    .await
    .map_err(|_| "Microphone worker interrupted.")??;
    {
        let mut session = lock_session(rt);
        let current = session
            .voice
            .live
            .as_mut()
            .filter(|v| Arc::ptr_eq(&v.alive, &grant.alive))
            .ok_or("Live ended.")?;
        current.microphone = Some(mic);
    }
    notify(app, "ready", "");
    let mut timer = tokio::time::interval(Duration::from_millis(40));
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut last_bounds = None::<Rect>;
    let mut pointer = None;
    let mut revision = 0u64;
    let mut next_capture = Instant::now();
    let mut video = live::VideoSchedule::default();
    let mut ink_until = None::<Instant>;
    let mut capturing = false;
    let (tx, mut frames) = tokio::sync::mpsc::channel(1);
    let mut focus = false;
    // Stay below the uncompressed provider's default audiovisual session limit.
    let deadline = tokio::time::sleep(Duration::from_secs(110));
    tokio::pin!(deadline);
    loop {
        if !grant.alive.load(Ordering::Acquire) {
            return Err("Live stream could not keep up. Reconnect to resume.");
        }
        tokio::select! {
            _=&mut deadline=>return Ok(()),
            _=timer.tick()=>{
                let now=Instant::now();
                let onset=speech_onset_ms.swap(0,Ordering::AcqRel);
                if onset!=0 {
                    // push_audio already requested the onset keyframe. A fresh
                    // capture may even have arrived before this timer tick.
                    let tl=grant.timeline.lock().unwrap_or_else(|e|e.into_inner());
                    pointer=pointer_at(&tl,onset-1);
                    drop(tl);
                    next_capture=now;
                    ink_until=None;
                    overlay::hide(app);
                    notify(app,"interrupted","");
                } else if ink_until.is_some_and(|end|now>=end) {
                    ink_until=None;
                    overlay::hide(app);
                }
                // Timestamp the pointer when observed, never at the start of
                // an earlier blocking capture. It remains local to this window.
                if let Some(bounds)=last_bounds {
                    let sample=Desktop.cursor().filter(|p|focus && contains(bounds,p.x,p.y));
                    let at=now_ms();
                    let mut tl=grant.timeline.lock().unwrap_or_else(|e|e.into_inner());
                    match sample{
                        Some(p)=>{tl.push_cursor(at,p.x,p.y);}
                        None=>tl.clear_cursor(),
                    }
                }
                if !capturing && now>=next_capture {
                    capturing=true;
                    next_capture=now+Duration::from_millis(500);
                    let sink=tx.clone();
                    let generation=grant.gate.generation();
                    let active=grant.alive.clone();
                    tauri::async_runtime::spawn_blocking(move||{
                        if !active.load(Ordering::Acquire){return}
                        let captured_ms=now_ms();
                        let frame=Desktop.resolve_window(scope).and_then(|window|{
                            if !active.load(Ordering::Acquire){return Err("Live ended.")}
                            let view=Desktop.snapshot(scope,generation)?;
                            view.check_disclosure()?;
                            if !view.semantic_available {return Err("Cannot check private controls. Sharing stopped.");}
                            let captured=Desktop.capture_frame(scope)?;
                            let after_view=Desktop.snapshot(scope,generation)?;
                            after_view.check_disclosure()?;
                            if !after_view.semantic_available{return Err("Window access lost.");}
                            let after=Desktop.resolve_window(scope)?;
                            if window.title!=after.title||window.bounds!=after.bounds{return Err("Window changed during Live capture.")}
                            Ok((generation,captured_ms,after,captured))
                        });
                        let _=sink.try_send(frame);
                    });
                }
            }
            Some(frame)=frames.recv()=>{
                let (generation,at_ms,window,captured)=frame?;
                capturing=false;
                if !grant.alive.load(Ordering::Acquire){return Ok(())}
                if generation!=grant.gate.generation(){
                    next_capture=Instant::now();
                    continue;
                }
                focus=window.is_focused;
                let bounds=window.bounds;
                if last_bounds!=Some(bounds)||!focus {
                    pointer=None;
                    grant.timeline.lock().unwrap_or_else(|e|e.into_inner()).clear_cursor();
                }
                last_bounds=Some(bounds);
                revision+=1;
                let stamp=live::Stamp{generation,revision,at_ms};
                let view=Visual{stamp,bounds,title:hash_bytes(window.title.as_bytes()),digest:captured.digest,
                    hash:hash_bytes(&captured.jpeg)};
                let changed=grant.scenes().observe(view);
                if changed||!focus {
                    ink_until=None;
                    overlay::hide(app);
                }
                // Sample *only* on capture completion. A speech edge cannot
                // flush an older buffered frame before the new capture arrives.
                let jpeg={
                    let mut tl=grant.timeline.lock().unwrap_or_else(|e|e.into_inner());
                    if generation!=grant.gate.generation()||
                        !tl.offer_frame(Frame{at_ms,revision,jpeg:captured.jpeg,changed}){continue}
                    video.sample(&mut tl,now_ms(),grant.alive.load(Ordering::Acquire))
                };
                if let Some(jpeg)=jpeg {
                    let data_url=native::encode_jpeg_data_url(&jpeg);
                    if generation!=grant.gate.generation() {continue}
                    grant.scenes().eligible=Some(view);
                    if !feed.frame(stamp,&data_url){return Err("Live video input closed.");}
                }
            }
            event=rx.recv()=>{
                if !grant.alive.load(Ordering::Acquire){return Ok(())}
                match event{
                    Some(Event::Sent(stamp))=>grant.scenes().acknowledge(stamp),
                    Some(Event::Interrupted)=>{ink_until=None;overlay::hide(app);notify(app,"interrupted","");}
                    Some(Event::Guide{text,rect})=>{
                        let Some((norm,stamp))=rect else { notify(app,"guide",&text);continue; };
                        let Some(sent)=grant.scenes().mark(stamp) else { continue; };
                        if !focus || !grant.check(Some(stamp),access)? {continue;}
                        let current=Desktop.resolve_window(scope)?;
                        if !current.is_focused||current.bounds!=sent.bounds||
                            hash_bytes(current.title.as_bytes())!=sent.title ||
                            now_ms().saturating_sub(stamp.at_ms)>=3000 ||
                            !grant.check(Some(stamp),access)? {continue;}
                        let bounds=Rect::from_normalized_in(sent.bounds,norm);
                        let at_pointer=pointer.is_some_and(|p|contains(bounds,p.x,p.y));
                        let label=if at_pointer {"Live Guide · at your pointer"}else{"Live Guide"};
                        notify(app,"guide",&text);
                        let mark=OverlayMark{revision:stamp.revision,window_id:scope.id,element_id:None,label:label.into(),instruction:text,bounds,color:"#ffe05c".into(),badge:None};
                        if overlay::show(app,sent.bounds,vec![mark]).is_ok(){
                            ink_until=Some(Instant::now()+Duration::from_millis(1400));
                        }
                        if !grant.alive.load(Ordering::Acquire)||grant.gate.generation()!=stamp.generation{overlay::hide(app)}
                    }
                    Some(Event::Transcript{text})=>notify(app,"transcript",&text),
                    Some(Event::Error{message})=>return Err(message),
                    Some(Event::Closed)|None=>return Ok(()),
                    Some(Event::Ready)=>{}
                }
            }
        }
    }
}

fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOUNDS: Rect = Rect {
        x: -200.,
        y: 10.,
        width: 100.,
        height: 50.,
    };

    fn visual(revision: u64, gray: u8) -> Visual {
        Visual {
            stamp: live::Stamp {
                generation: 0,
                revision,
                at_ms: revision * 500,
            },
            bounds: BOUNDS,
            title: 1,
            digest: Some([gray; 256]),
            hash: revision,
        }
    }

    #[test]
    fn accumulated_change_retires_ink_and_only_written_frames_set_the_baseline() {
        let mut state = Scenes::default();
        let first = visual(1, 100);
        assert!(state.observe(first));
        state.eligible = Some(first);
        assert!(state.mark(first.stamp).is_none());
        state.acknowledge(first.stamp);
        assert!(!state.observe(visual(2, 104)));
        // Deltas of 4 each would never trigger if compared to adjacent captures.
        let moved = visual(3, 108);
        assert!(state.observe(moved));
        assert!(state.mark(first.stamp).is_none());
        state.eligible = Some(moved);
        state.acknowledge(first.stamp);
        assert!(state.mark(moved.stamp).is_none());
        state.acknowledge(moved.stamp);
        assert!(state.mark(moved.stamp).is_some());
        assert!(!state.observe(visual(4, 108)));
        assert!(state.observe(Visual { title: 2, ..moved }));
        assert!(state.mark(moved.stamp).is_none());
    }

    #[test]
    fn stop_scope_and_speech_recheck_at_send_including_same_millisecond_capture() {
        let grant = Grant::new(Scope { id: 3, pid: 2 }, Arc::new(AtomicBool::new(true)));
        let frame = visual(1, 100);
        grant.scenes().eligible = Some(frame);
        assert_eq!(
            grant.check(Some(frame.stamp), |scope, bounds| scope == grant.scope
                && bounds == Some(BOUNDS)),
            Ok(true)
        );
        assert!(grant.check(Some(frame.stamp), |_, _| false).is_err());
        assert!(grant.check(None, |_, _| false).is_err());
        assert_eq!(
            grant.check(Some(frame.stamp), |_, _| {
                grant.timeline.lock().unwrap().push_audio_with_vad(
                    frame.stamp.at_ms,
                    [900; 320],
                    true,
                );
                true
            }),
            Ok(false)
        );
        assert_eq!(
            grant.check(Some(frame.stamp), |_, _| panic!("stale frame")),
            Ok(false)
        );
        let mut fresh = frame;
        fresh.stamp.generation = grant.gate.generation();
        fresh.stamp.revision += 1;
        assert!(grant.scenes().observe(fresh));
        grant.scenes().eligible = Some(fresh);
        assert_eq!(grant.check(Some(fresh.stamp), |_, _| true), Ok(true));
        assert_eq!(
            grant.check(Some(fresh.stamp), |_, _| {
                grant.alive.store(false, Ordering::Release);
                true
            }),
            Ok(false)
        );
        assert!(grant.check(None, |_, _| panic!("stopped")).is_err());
    }

    #[test]
    fn local_guide_uses_only_a_recent_in_scope_pointer_at_speech_onset() {
        let mut history = MediaTimeline::new(1);
        history.push_cursor(40, -150., 30.);
        history.push_cursor(80, -100., 60.);
        let prior = pointer_at(&history, 50).unwrap();
        assert!(contains(BOUNDS, prior.x, prior.y));
        assert!(!contains(BOUNDS, -100., 60.));
        assert!(pointer_at(&history, 181).is_none());
        history.clear_cursor();
        assert!(pointer_at(&history, 90).is_none());
    }
}
