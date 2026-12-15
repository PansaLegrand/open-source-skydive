//! A bounded, explicitly approved microphone + selected-window connection.
//! A provider can emit words or a transient guide. It never receives an actuator.
use crate::{
    live::{self, Event},
    native::{self, Desktop, DisplaySurface, OverlayMark, Rect, Scope, UserPriorityMonitor},
    overlay,
    session::{check_main, lock_session, Runtime},
    smoke_requested,
    voice::Microphone,
};
use serde::Serialize;
use skydive_realtime_session::{now_ms, MediaTimeline, VoiceEdge};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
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
        active: s.live.is_some(),
    })
}
#[tauri::command]
pub fn stop_live(
    window: WebviewWindow,
    app: AppHandle,
    state: State<'_, Runtime>,
) -> Result<(), &'static str> {
    check_main(&window)?;
    let live = lock_session(&state).live.take();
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
    let scope = s.scope().ok_or("Choose a window before starting Live.")?;
    if !s.live_config.ready() {
        return Err("Live provider is not configured.");
    }
    let id = s.begin_turn()?;
    let alive = Arc::new(AtomicBool::new(true));
    let (tx, rx) = tokio::sync::mpsc::channel(32);
    let active = alive.clone();
    let handle = live::start(s.live_config.clone(), move |event| {
        if active.load(Ordering::Acquire) && tx.try_send(event).is_err() {
            active.store(false, Ordering::Release);
        }
    })?;
    let feed = handle.input();
    let runtime = Arc::clone(&state);
    let running = alive.clone();
    let worker = tokio::spawn(async move {
        let outcome = run(&app, &runtime, scope, running, feed, rx).await;
        let mut s = lock_session(&runtime);
        if !s.current(id) || s.live.is_none() {
            return;
        }
        s.live.take();
        drop(s);
        overlay::hide(&app);
        match outcome {
            Ok(()) => notify(&app, "closed", "Session ended."),
            Err(m) => notify(&app, "error", m),
        }
    })
    .abort_handle();
    s.live = Some(Running {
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

async fn run(
    app: &AppHandle,
    rt: &Runtime,
    scope: Scope,
    alive: Arc<AtomicBool>,
    feed: live::Input,
    mut rx: tokio::sync::mpsc::Receiver<Event>,
) -> Result<(), &'static str> {
    notify(app, "connecting", "");
    if !matches!(rx.recv().await, Some(Event::Ready)) {
        return Err("Live setup failed. Check model, endpoint and account.");
    }
    let running = alive.clone();
    let timeline = Arc::new(Mutex::new(MediaTimeline::new(1)));
    let mic_timeline = timeline.clone();
    let audio = feed.clone();
    let voice_started = Arc::new(AtomicBool::new(false));
    let interrupt = voice_started.clone();
    let mic = tauri::async_runtime::spawn_blocking(move || {
        Microphone::start(move |pcm| {
            if !running.load(Ordering::Acquire) {
                return;
            }
            let edge = mic_timeline
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push_audio(now_ms(), pcm);
            if edge == Some(VoiceEdge::Started) {
                interrupt.store(true, Ordering::Release)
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
            .live
            .as_mut()
            .filter(|v| Arc::ptr_eq(&v.alive, &alive))
            .ok_or("Live ended.")?;
        current.microphone = Some(mic);
    }
    notify(app, "ready", "");
    let mut timer = tokio::time::interval(Duration::from_millis(40));
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut latest = None;
    let mut sent_at = None::<Instant>;
    let mut next_capture = Instant::now();
    let mut ink_until = None::<Instant>;
    let mut capturing = false;
    let (tx, mut frames) = tokio::sync::mpsc::channel(1);
    let mut keyframe = true;
    let mut focus = false;
    // Stay below the uncompressed provider's default audiovisual session limit.
    let deadline = tokio::time::sleep(Duration::from_secs(110));
    tokio::pin!(deadline);
    loop {
        if !alive.load(Ordering::Acquire) {
            return Err("Live stream could not keep up. Reconnect to resume.");
        }
        tokio::select! {
            _=&mut deadline=>return Ok(()),
            _=timer.tick()=>{
                let now=Instant::now();
                if voice_started.swap(false,Ordering::AcqRel){
                    keyframe=true;ink_until=None;overlay::hide(app);notify(app,"interrupted","");
                }else if ink_until.is_some_and(|end|now>=end){
                    ink_until=None;overlay::hide(app)
                }
                if !capturing&&now>=next_capture{
                    capturing=true;
                    next_capture=now+Duration::from_millis(500);
                    let sink=tx.clone();
                    tauri::async_runtime::spawn_blocking(move||{
                        let frame=Desktop.resolve_window(scope).and_then(|window|{
                            let jpeg=Desktop.capture(scope)?;
                            let after=Desktop.resolve_window(scope)?;
                            if window.title!=after.title||window.bounds!=after.bounds{return Err("Window changed during Live capture.")}
                            Ok((after,jpeg,Desktop.cursor()))
                        });
                        let _=sink.try_send(frame);
                    });
                }
            }
            Some(frame)=frames.recv()=>{
                let (window,jpeg,cursor)=frame?;
                capturing=false;
                if !alive.load(Ordering::Acquire){return Ok(())}
                focus=window.is_focused;
                let bounds=window.bounds;
                if let Some(point)=cursor{
                    if point.x>=bounds.x && point.x<bounds.x+bounds.width && point.y>=bounds.y && point.y<bounds.y+bounds.height{
                        timeline.lock().unwrap_or_else(|e|e.into_inner()).push_cursor(now_ms(),point.x,point.y);
                    }
                }
                let changed=latest.as_ref().is_none_or(|(_,old)|old!=&jpeg);
                if changed||!focus{ink_until=None;overlay::hide(app);}
                if (keyframe||changed)&&feed.frame(&jpeg){
                    sent_at=Some(Instant::now());keyframe=false;
                }
                latest=Some((bounds,jpeg));
            }
            event=rx.recv()=>{
                if !alive.load(Ordering::Acquire){return Ok(())}
                match event{
                    Some(Event::Interrupted)=>{ink_until=None;overlay::hide(app);notify(app,"interrupted","");}
                    Some(Event::Guide{text,rect})=>{
                        notify(app,"guide",&text);
                        if let (Some(norm),Some((bounds,_)))=(rect,latest.as_ref()){
                            if !focus || sent_at.is_none_or(|t| t.elapsed()>Duration::from_secs(3)){continue;}
                            let current=Desktop.resolve_window(scope)?;
                            if !current.is_focused||current.bounds!=*bounds{continue;}
                            let mark=OverlayMark{revision:now_ms(),window_id:scope.id,element_id:None,label:"Live Guide".into(),instruction:text,bounds:Rect::from_normalized_in(*bounds,norm),color:"#ffe05c".into(),badge:None};
                            if alive.load(Ordering::Acquire)&&overlay::show(app,*bounds,vec![mark]).is_ok(){
                                ink_until=Some(Instant::now()+Duration::from_millis(1400));
                            }
                            if !alive.load(Ordering::Acquire){overlay::hide(app)}
                        }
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
