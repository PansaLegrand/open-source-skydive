//! Explicit opt-in, one private WSS connection per Gemini Live Guide session.
//! The endpoint, credentials, media and provider errors stay out of diagnostics.
//! No provider message reaches a mutation API.
use futures_util::{SinkExt, StreamExt};
use skydive_realtime_session::gemini::{self, LiveEvent};
use skydive_realtime_session::MediaTimeline;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::Duration;
use tokio::{
    net::TcpStream,
    sync::{mpsc, watch},
    task::AbortHandle,
    time::{self, timeout, Instant},
};
use tokio_tungstenite::{
    connect_async_with_config,
    tungstenite::{
        client::IntoClientRequest,
        http::{HeaderValue, Request},
        protocol::WebSocketConfig,
        Message,
    },
    MaybeTlsStream, WebSocketStream,
};

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;
type Result<T> = std::result::Result<T, &'static str>;
const CONFIG_ERROR: &str =
    "Configure a private WSS endpoint, Live model and key before connecting.";
const TRANSPORT_ERROR: &str = "Live connection unavailable or interrupted.";
const SETUP_ERROR: &str = "Live setup failed. Check your endpoint, model and account access.";
const MAX_MESSAGE: usize = 1_048_576;

#[derive(Clone, Default)]
pub struct Config {
    endpoint: String,
    key: String,
    model: String,
}

impl Config {
    pub fn from_env() -> Self {
        let read = |name| std::env::var(name).unwrap_or_default().trim().to_owned();
        Self {
            endpoint: read("SKY_LIVE_URL"),
            key: read("SKY_LIVE_KEY"),
            model: read("SKY_LIVE_MODEL"),
        }
    }
    pub fn ready(&self) -> bool {
        self.request().is_ok()
    }
    fn request(&self) -> Result<Request<()>> {
        let url = reqwest::Url::parse(&self.endpoint).map_err(|_| CONFIG_ERROR)?;
        let model = self.model.strip_prefix("models/").unwrap_or(&self.model);
        if url.scheme() != "wss"
            || url.host().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || model.is_empty()
            || model.len() > 256
            || !model
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-._".contains(&c))
            || self.key.is_empty()
            || self.key.len() > 4096
        {
            return Err(CONFIG_ERROR);
        }
        let mut req = url
            .as_str()
            .into_client_request()
            .map_err(|_| CONFIG_ERROR)?;
        let mut secret = HeaderValue::from_str(&self.key).map_err(|_| CONFIG_ERROR)?;
        secret.set_sensitive(true);
        req.headers_mut().insert("x-goog-api-key", secret);
        Ok(req)
    }
}

// Internal receipt only. No generation, pointer or frame metadata is on the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub generation: u64,
    pub revision: u64,
    pub at_ms: u64,
}

#[derive(Clone)]
pub enum Event {
    Sent(Stamp),
    Ready,
    Transcript {
        text: String,
    },
    Guide {
        text: String,
        rect: Option<([u16; 4], Stamp)>,
    },
    Interrupted,
    Closed,
    Error {
        message: &'static str,
    },
}

type Audio = (Instant, Vec<u8>);
type Frame = Option<(Stamp, Arc<str>)>;
// False discards a superseded frame. Lost consent or scope ends the connection.
type Validate = dyn Fn(Option<Stamp>) -> Result<bool> + Send + Sync;
struct Access {
    ready: Arc<AtomicBool>,
    validate: Box<Validate>,
}
impl Access {
    fn allows(&self, frame: Option<Stamp>) -> Result<bool> {
        if !self.ready.load(Ordering::Acquire) {
            return Err(TRANSPORT_ERROR);
        }
        let current = (self.validate)(frame)?;
        Ok(current && self.ready.load(Ordering::Acquire))
    }
}

#[derive(Clone)]
pub struct Input {
    ready: Arc<AtomicBool>,
    audio: mpsc::Sender<Audio>,
    frames: watch::Sender<Frame>,
}
impl Input {
    /// Never block capture or queue unbounded audio behind a slow network.
    pub fn audio(&self, pcm: &[u8]) -> bool {
        if !self.ready.load(Ordering::Acquire)
            || pcm.is_empty()
            || pcm.len() > 16000
            || pcm.len() & 1 != 0
        {
            return false;
        }
        self.audio
            .try_send((Instant::now(), pcm.to_owned()))
            .is_ok()
    }

    /// Keep only the newest JPEG. Validate it with the protocol codec just
    /// before transmission, outside the host's capture/selection lock.
    pub fn frame(&self, stamp: Stamp, jpeg: &str) -> bool {
        if !self.ready.load(Ordering::Acquire) || jpeg.is_empty() || jpeg.len() > 4_000_023 {
            return false;
        }
        self.frames.send(Some((stamp, Arc::from(jpeg)))).is_ok()
    }
}

pub struct Handle {
    input: Input,
    abort: AbortHandle,
}
impl Handle {
    pub fn input(&self) -> Input {
        self.input.clone()
    }
    pub fn stop(&self) {
        self.input.ready.store(false, Ordering::Release);
        self.abort.abort();
        self.input.frames.send_replace(None);
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        self.stop()
    }
}

fn channels() -> (Input, mpsc::Receiver<Audio>, watch::Receiver<Frame>) {
    let (audio, rx) = mpsc::channel(8);
    let (frames, latest) = watch::channel(None);
    let input = Input {
        ready: Arc::new(AtomicBool::new(false)),
        audio,
        frames,
    };
    (input, rx, latest)
}

pub fn start(
    cfg: Config,
    validate: impl Fn(Option<Stamp>) -> Result<bool> + Send + Sync + 'static,
    on_event: impl Fn(Event) + Send + 'static,
) -> Result<Handle> {
    let request = cfg.request()?;
    let (input, rx, latest) = channels();
    let access = Access {
        ready: input.ready.clone(),
        validate: Box::new(validate),
    };
    let task = tokio::runtime::Handle::try_current()
        .map_err(|_| TRANSPORT_ERROR)?
        .spawn(async move {
            let mut emit = on_event;
            let result = run(request, cfg.model, rx, latest, &access, &mut emit).await;
            access.ready.store(false, Ordering::Release);
            match result {
                Ok(()) => emit(Event::Closed),
                Err(message) => emit(Event::Error { message }),
            }
        });
    Ok(Handle {
        input,
        abort: task.abort_handle(),
    })
}

async fn send(ws: &mut Socket, value: serde_json::Value) -> Result<()> {
    write_packet(ws, Message::text(value.to_string())).await
}

async fn write_packet(ws: &mut Socket, packet: Message) -> Result<()> {
    timeout(Duration::from_secs(4), ws.send(packet))
        .await
        .map_err(|_| TRANSPORT_ERROR)?
        .map_err(|_| TRANSPORT_ERROR)
}
async fn receive(ws: &mut Socket) -> Result<Vec<LiveEvent>> {
    match ws.next().await {
        Some(Ok(msg @ (Message::Text(_) | Message::Binary(_)))) => {
            let body = serde_json::from_slice(&msg.into_data()).map_err(|_| TRANSPORT_ERROR)?;
            gemini::decode(&body)
        }
        Some(Ok(Message::Ping(_) | Message::Pong(_))) => Ok(vec![]),
        None | Some(Ok(Message::Close(_))) => Ok(vec![LiveEvent::GoAway]),
        _ => Err(TRANSPORT_ERROR),
    }
}

async fn connect(request: Request<()>, model: &str) -> Result<Socket> {
    // tokio-tungstenite's async client performs a single upgrade, no redirects.
    let limits = WebSocketConfig::default()
        .max_message_size(Some(MAX_MESSAGE))
        .max_frame_size(Some(MAX_MESSAGE));
    let (ws, _) = connect_async_with_config(request, Some(limits), true)
        .await
        .map_err(|_| SETUP_ERROR)?;
    setup(ws, model).await
}

async fn setup(mut ws: Socket, model: &str) -> Result<Socket> {
    send(&mut ws, gemini::setup(model)).await?;
    loop {
        match receive(&mut ws).await?.as_slice() {
            [LiveEvent::Ready] => return Ok(ws),
            [] => continue,
            _ => return Err(SETUP_ERROR),
        }
    }
}

// Gemini cannot identify which of several delivered images a tool call used.
// Keep pre-speech captures local so they neither spend the one-image budget
// nor become a second possible source for the first spoken request.
#[derive(Default)]
pub(crate) struct VideoSchedule {
    sampled_generation: u64,
}

impl VideoSchedule {
    pub(crate) fn sample(
        &mut self,
        timeline: &mut MediaTimeline,
        now: u64,
        active: bool,
    ) -> Option<Vec<u8>> {
        let generation = timeline.gate.generation();
        // This session's timeline starts at zero and only speech advances it.
        // A short command can end before its first capture completes. Keep
        // that keyframe eligible, then defer idle updates until the next onset.
        if generation == 0 || (generation == self.sampled_generation && !timeline.speaking()) {
            return None;
        }
        let frame = timeline.sample(now, active)?;
        self.sampled_generation = generation;
        Some(frame.jpeg.clone())
    }
}

#[derive(Default)]
struct Turn {
    heard: String,
    answer: String,
    marked: bool,
    sent: Option<Stamp>,
    ambiguous: bool,
}
fn append(buf: &mut String, delta: &str) -> String {
    if buf.len() + delta.len() > 4096 {
        buf.clear()
    }
    buf.extend(delta.chars().take(1024));
    buf.clone()
}

impl Turn {
    fn delivered(&mut self, stamp: Stamp) {
        // The provider does not echo the input revision. Multiple frames in
        // one unfinished turn cannot safely be attributed to one rectangle.
        if self.sent.replace(stamp).is_some() {
            self.ambiguous = true;
        }
    }
    fn source(&self, now: u64) -> Option<Stamp> {
        self.sent.filter(|stamp| {
            !self.ambiguous
                && !self.marked
                && now.checked_sub(stamp.at_ms).is_some_and(|age| age < 3_000)
        })
    }
    fn handle(
        &mut self,
        event: LiveEvent,
        source: Option<Stamp>,
        emit: &mut impl FnMut(Event),
    ) -> Option<serde_json::Value> {
        match event {
            LiveEvent::Speech(delta) => emit(Event::Transcript {
                text: append(&mut self.heard, &delta),
            }),
            LiveEvent::Transcript(delta) if !self.marked => emit(Event::Guide {
                text: append(&mut self.answer, &delta),
                rect: None,
            }),
            LiveEvent::Guide {
                id,
                label,
                instruction,
                rect,
            } => {
                if let Some(stamp) = source {
                    self.marked = true;
                    emit(Event::Guide {
                        text: format!("{label} — {instruction}"),
                        rect: Some((rect, stamp)),
                    });
                }
                return Some(gemini::reply(&id, source.is_some()));
            }
            LiveEvent::Cancel(_) | LiveEvent::Interrupted => {
                *self = Self::default();
                emit(Event::Interrupted);
            }
            LiveEvent::TurnComplete => *self = Self::default(),
            _ => {}
        }
        None
    }
}

async fn run(
    request: Request<()>,
    model: String,
    audio: mpsc::Receiver<Audio>,
    frames: watch::Receiver<Frame>,
    access: &Access,
    emit: &mut impl FnMut(Event),
) -> Result<()> {
    let ws = timeout(Duration::from_secs(16), connect(request, &model))
        .await
        .map_err(|_| SETUP_ERROR)??;
    pump(ws, audio, frames, access, emit).await
}

async fn pump(
    mut ws: Socket,
    mut audio: mpsc::Receiver<Audio>,
    mut frames: watch::Receiver<Frame>,
    access: &Access,
    emit: &mut impl FnMut(Event),
) -> Result<()> {
    access.ready.store(true, Ordering::Release);
    emit(Event::Ready);
    // The first frame can be sent immediately. Subsequent changes coalesce
    // until the Gemini Live one-image-per-second budget is available again.
    let mut next_frame = Instant::now();
    let mut turn = Turn::default();
    loop {
        tokio::select! {
            result = receive(&mut ws) => {
                for event in result? {
                    if matches!(event, LiveEvent::GoAway) {
                        return Ok(());
                    }
                    let mut source = None;
                    if matches!(event, LiveEvent::Guide { .. }) {
                        if let Some(stamp) = turn.source(skydive_realtime_session::now_ms()) {
                            if access.allows(Some(stamp))? { source=Some(stamp); }
                        }
                    }
                    if let Some(reply) = turn.handle(event, source, emit) {
                        send(&mut ws, reply).await?;
                    }
                }
            },
            next = audio.recv() => {
                let Some((stamp, pcm)) = next else { return Ok(()) };
                if stamp.elapsed() < Duration::from_millis(320) {
                    let packet=Message::text(gemini::audio(&pcm)?.to_string());
                    if access.allows(None)? && stamp.elapsed()<Duration::from_millis(320) {
                        write_packet(&mut ws, packet).await?;
                    }
                }
            },
            changed = async {
                time::sleep_until(next_frame).await;
                frames.changed().await
            } => {
                if changed.is_err() {
                    return Ok(());
                }
                let frame = frames.borrow_and_update().clone();
                if let Some((stamp, data)) = frame {
                    // Prepare the full payload before checking the final media grant.
                    let packet=Message::text(gemini::jpeg(&data)?.to_string());
                    if access.allows(Some(stamp))?
                        && skydive_realtime_session::now_ms().checked_sub(stamp.at_ms).is_some_and(|age| age <= 1_500) {
                        write_packet(&mut ws, packet).await?;
                        turn.delivered(stamp);
                        emit(Event::Sent(stamp));
                        next_frame = Instant::now()+Duration::from_secs(1);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use tokio::net::TcpListener;

    fn stamp(revision: u64) -> Stamp {
        Stamp {
            generation: 0,
            revision,
            at_ms: 0,
        }
    }
    // Virtual capture and successful writes. No socket, microphone or window.
    fn capture(
        timeline: &mut MediaTimeline,
        schedule: &mut VideoSchedule,
        turn: &mut Turn,
        at_ms: u64,
        revision: u64,
    ) -> Stamp {
        let stamp = Stamp {
            generation: timeline.gate.generation(),
            revision,
            at_ms,
        };
        assert!(timeline.offer_frame(skydive_realtime_session::Frame {
            at_ms,
            revision,
            jpeg: vec![0xff, 0xd8, 0xff, 0xd9],
            changed: true,
        }));
        if schedule.sample(timeline, at_ms, true).is_some() {
            turn.delivered(stamp);
        }
        stamp
    }

    #[test]
    fn first_spoken_guide_after_idle_has_one_fresh_source() {
        let mut timeline = MediaTimeline::new(1);
        let mut schedule = VideoSchedule::default();
        let mut turn = Turn::default();
        capture(&mut timeline, &mut schedule, &mut turn, 0, 1);
        timeline.push_audio_with_vad(1_300, [900; 320], true);
        let current = capture(&mut timeline, &mut schedule, &mut turn, 1_320, 2);
        let source = turn.source(1_450);
        assert_eq!(source, Some(current));
        let guide = LiveEvent::Guide {
            id: "first".into(),
            label: "Format".into(),
            instruction: "Choose Format".into(),
            rect: [10, 20, 50, 70],
        };
        let mut marks = Vec::new();
        let reply = turn.handle(guide, source, &mut |event| {
            if let Event::Guide {
                rect: Some((_, stamp)),
                ..
            } = event
            {
                marks.push(stamp);
            }
        });
        assert_eq!(reply, Some(gemini::reply("first", true)));
        assert_eq!(marks, [current]);
        assert_eq!(turn.source(1_451), None);
    }

    #[test]
    fn idle_changes_keep_the_budget_for_short_commands_and_later_turns() {
        let mut timeline = MediaTimeline::new(1);
        let mut schedule = VideoSchedule::default();
        let mut turn = Turn::default();
        for (revision, at_ms) in [(1, 0), (2, 500), (3, 1_000)] {
            capture(&mut timeline, &mut schedule, &mut turn, at_ms, revision);
            assert!(turn.sent.is_none());
        }
        timeline.push_audio_with_vad(1_020, [900; 320], true);
        for block in 1..=12 {
            timeline.push_audio_with_vad(1_020 + 20 * block, [0; 320], false);
        }
        assert!(!timeline.speaking());
        let first = capture(&mut timeline, &mut schedule, &mut turn, 1_280, 4);
        assert_eq!(turn.source(1_300), Some(first));
        turn.handle(LiveEvent::TurnComplete, None, &mut |_| {});
        capture(&mut timeline, &mut schedule, &mut turn, 2_400, 5);
        assert!(turn.sent.is_none());

        timeline.push_audio_with_vad(2_420, [900; 320], true);
        let next = capture(&mut timeline, &mut schedule, &mut turn, 2_440, 6);
        assert_eq!(turn.source(2_450), Some(next));
        assert_eq!(turn.source(2_439), None);
        assert_eq!(turn.source(5_440), None);
    }

    #[test]
    fn local_onset_does_not_clear_an_unfinished_providers_ambiguity() {
        let mut timeline = MediaTimeline::new(1);
        let mut schedule = VideoSchedule::default();
        let mut turn = Turn::default();
        timeline.push_audio_with_vad(20, [900; 320], true);
        let first = capture(&mut timeline, &mut schedule, &mut turn, 40, 1);
        // Rate limiting still applies even when the user starts correcting.
        timeline.push_audio_with_vad(540, [900; 320], true);
        capture(&mut timeline, &mut schedule, &mut turn, 560, 2);
        assert_eq!(turn.sent, Some(first));
        let second = capture(&mut timeline, &mut schedule, &mut turn, 1_060, 3);
        assert_ne!(first.generation, second.generation);
        assert_eq!(turn.sent, Some(second));
        assert_eq!(turn.source(1_080), None);
        turn.handle(LiveEvent::Cancel(vec!["stale".into()]), None, &mut |_| {});
        assert_eq!(turn.source(1_090), None);
    }

    #[test]
    fn marks_require_a_single_written_frame_in_this_turn() {
        let mut turn = Turn::default();
        assert_eq!(turn.source(0), None);
        turn.delivered(stamp(1));
        assert_eq!(turn.source(2_999), Some(stamp(1)));
        assert_eq!(turn.source(3_000), None);
        turn.delivered(stamp(2));
        assert_eq!(turn.source(200), None);
        turn.handle(LiveEvent::TurnComplete, None, &mut |_| {});
        assert_eq!(turn.source(200), None);
        turn.delivered(stamp(3));
        assert_eq!(turn.source(200), Some(stamp(3)));
        turn.handle(LiveEvent::Interrupted, None, &mut |_| {});
        assert_eq!(turn.source(200), None);
    }
    #[test]
    fn credentials_are_sensitive_headers_only() {
        let mut cfg = Config {
            endpoint: "wss://example.invalid/ws".into(),
            model: "models/test-live".into(),
            key: "sample-token".into(),
        };
        let request = cfg.request().unwrap();
        assert!(!request.uri().to_string().contains("sample-token"));
        let key = &request.headers()["x-goog-api-key"];
        assert!(key.is_sensitive());
        assert_eq!(key, "sample-token");
        for bad in [
            "",
            "ws://example.invalid/ws",
            "wss://someone@example.invalid/ws",
            "wss://example.invalid/ws?key=token",
            "wss://example.invalid/ws#private",
        ] {
            cfg.endpoint = bad.into();
            assert!(!cfg.ready());
        }
        assert!(!Config::default().ready());
    }

    #[test]
    fn bounded_media_queues_and_stop() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let (input, mut rx, latest) = channels();
        assert!(!input.audio(&[0, 0]));
        assert!(!input.frame(stamp(0), "before-setup"));
        input.ready.store(true, Ordering::Release);
        assert!(!input.audio(&[1]));
        assert!(!input.audio(&[0; 16002]));
        for i in 0..8 {
            assert!(input.audio(&[i, 0]));
        }
        assert!(!input.audio(&[9, 0]));
        assert_eq!(rx.try_recv().unwrap().1, vec![0, 0]);
        assert!(input.frame(stamp(1), "old"));
        assert!(input.frame(stamp(2), "new"));
        assert_eq!(&*latest.borrow().as_ref().unwrap().1, "new");
        let job = runtime.spawn(std::future::pending::<()>());
        let handle = Handle {
            input,
            abort: job.abort_handle(),
        };
        let copy = handle.input();
        drop(handle);
        assert!(runtime.block_on(job).unwrap_err().is_cancelled());
        assert!(!copy.audio(&[0, 0]));
        assert!(!copy.frame(stamp(3), "after-stop"));
        assert!(latest.borrow().is_none());
    }

    #[test]
    fn reject_unseen_targets_and_reset_interrupted_turns() {
        let guide = LiveEvent::Guide {
            id: "test".into(),
            label: "Menu".into(),
            instruction: "Choose".into(),
            rect: [1, 2, 3, 4],
        };
        let mut turn = Turn::default();
        let reply = turn
            .handle(guide, None, &mut |_| panic!("no frame"))
            .unwrap();
        assert_eq!(
            reply["toolResponse"]["functionResponses"][0]["response"]["accepted"],
            false
        );
        turn.handle(LiveEvent::Speech("old".into()), None, &mut |_| {});
        turn.handle(LiveEvent::Interrupted, None, &mut |e| {
            assert!(matches!(e, Event::Interrupted))
        });
        turn.handle(LiveEvent::Speech("new".into()), None, &mut |e| {
            assert!(matches!(e,Event::Transcript{text} if text=="new"))
        });
    }

    // No TLS exception in production. The local fake peer below starts after
    // a WebSocket upgrade and exercises only the post-upgrade protocol.
    #[test]
    fn permission_loss_at_transport_prevents_media_transmission() {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                timeout(Duration::from_secs(5), async {
                    for audio in [true, false] {
                        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
                        let address = listener.local_addr().unwrap();
                        let peer = tokio::spawn(async move {
                            let (socket, _) = listener.accept().await.unwrap();
                            let mut ws = tokio_tungstenite::accept_async(socket).await.unwrap();
                            if let Some(Ok(msg)) = ws.next().await {
                                assert!(!msg.is_text() && !msg.is_binary(), "unexpected media");
                            }
                        });
                        let raw = MaybeTlsStream::Plain(TcpStream::connect(address).await.unwrap());
                        let (ws, _) =
                            tokio_tungstenite::client_async(format!("ws://{address}/"), raw)
                                .await
                                .unwrap();
                        let (input, rx, frames) = channels();
                        let access = Access {
                            ready: input.ready.clone(),
                            validate: Box::new(move |frame| {
                                assert_eq!(frame.is_none(), audio);
                                Err("permission revoked")
                            }),
                        };
                        let result = pump(ws, rx, frames, &access, &mut |event| {
                            assert!(matches!(event, Event::Ready));
                            if audio {
                                assert!(input.audio(&[2, 0]));
                            } else {
                                let view = Stamp {
                                    at_ms: skydive_realtime_session::now_ms(),
                                    ..stamp(9)
                                };
                                assert!(input.frame(view, "data:image/jpeg;base64,/9j/2Q=="));
                            }
                        })
                        .await;
                        assert_eq!(result, Err("permission revoked"));
                        peer.await.unwrap();
                    }
                })
                .await
                .expect("local revocation check timed out");
            });
    }

    #[test]
    fn local_peer_requires_setup_and_receives_only_newest_frame() {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                timeout(Duration::from_secs(5), exchange())
                    .await
                    .expect("loopback stalled");
            });
    }

    async fn exchange() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let peer = tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
            let first = ws.next().await.unwrap().unwrap();
            let setup: Value = serde_json::from_slice(&first.into_data()).unwrap();
            assert_eq!(setup["setup"]["model"], "models/test-live");
            ws.send(Message::text(r#"{"setupComplete":{}}"#))
                .await
                .unwrap();
            let mut media = Vec::new();
            for _ in 0..2 {
                let raw = ws.next().await.unwrap().unwrap();
                media.push(serde_json::from_slice::<Value>(&raw.into_data()).unwrap());
            }
            assert!(media.contains(&gemini::audio(&[1, 2]).unwrap()));
            assert!(media.contains(&gemini::jpeg("/9j/2Q==").unwrap()));
            let tool = json!({"toolCall":{"functionCalls":[{"name":"guide_rect","id":"one","args":{"label":"Search","instruction":"Choose","rect":[20,30,80,90]}}]}});
            ws.send(Message::binary(tool.to_string().into_bytes()))
                .await
                .unwrap();
            let reply = ws.next().await.unwrap().unwrap();
            assert_eq!(
                serde_json::from_slice::<Value>(&reply.into_data()).unwrap(),
                gemini::reply("one", true)
            );
            ws.send(Message::text(r#"{"goAway":{}}"#)).await.unwrap();
        });
        let raw = MaybeTlsStream::Plain(TcpStream::connect(address).await.unwrap());
        let (client, _) = tokio_tungstenite::client_async(format!("ws://{address}/"), raw)
            .await
            .unwrap();
        let ws = setup(client, "test-live").await.unwrap();
        let (input, rx, frames) = channels();
        let mut marked = false;
        let access = Access {
            ready: input.ready.clone(),
            validate: Box::new(|_| Ok(true)),
        };
        let mut acknowledged = false;
        pump(ws, rx, frames, &access, &mut |e| match e {
            Event::Ready => {
                assert!(input.audio(&[1, 2]));
                assert!(input.frame(stamp(4), "obsolete"));
                let latest = Stamp {
                    at_ms: skydive_realtime_session::now_ms(),
                    ..stamp(5)
                };
                assert!(input.frame(latest, "data:image/jpeg;base64,/9j/2Q=="));
            }
            Event::Sent(sent) => {
                assert_eq!(sent.revision, 5);
                acknowledged = true;
            }
            Event::Guide {
                rect: Some(([20, 30, 80, 90], sent)),
                ..
            } => {
                assert!(acknowledged);
                assert_eq!(sent.revision, 5);
                marked = true;
            }
            _ => panic!("unexpected event"),
        })
        .await
        .unwrap();
        assert!(marked);
        peer.await.unwrap();
    }
}
