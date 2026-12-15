//! Explicit opt-in, one private WSS connection per Gemini Live Guide session.
//! The endpoint, credentials, media and provider errors stay out of diagnostics.
//! No provider message reaches a mutation API.
use futures_util::{SinkExt, StreamExt};
use serde::Serialize;
use skydive_realtime_session::gemini::{self, LiveEvent};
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

#[derive(Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Event {
    Ready,
    Transcript {
        text: String,
    },
    Guide {
        text: String,
        rect: Option<[u16; 4]>,
    },
    Interrupted,
    Closed,
    Error {
        message: &'static str,
    },
}

type Audio = (Instant, Vec<u8>);
type Frame = Option<(Instant, Arc<str>)>;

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
    pub fn frame(&self, jpeg: &str) -> bool {
        if !self.ready.load(Ordering::Acquire) || jpeg.is_empty() || jpeg.len() > 4_000_023 {
            return false;
        }
        self.frames
            .send(Some((Instant::now(), Arc::from(jpeg))))
            .is_ok()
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

pub fn start(cfg: Config, on_event: impl Fn(Event) + Send + 'static) -> Result<Handle> {
    let request = cfg.request()?;
    let (input, rx, latest) = channels();
    let ready = input.ready.clone();
    let task = tokio::runtime::Handle::try_current()
        .map_err(|_| TRANSPORT_ERROR)?
        .spawn(async move {
            let mut emit = on_event;
            let result = run(request, cfg.model, rx, latest, &ready, &mut emit).await;
            ready.store(false, Ordering::Release);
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
    timeout(
        Duration::from_secs(4),
        ws.send(Message::text(value.to_string())),
    )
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

#[derive(Default)]
struct Turn {
    heard: String,
    answer: String,
    marked: bool,
}
fn append(buf: &mut String, delta: &str) -> String {
    if buf.len() + delta.len() > 4096 {
        buf.clear()
    }
    buf.extend(delta.chars().take(1024));
    buf.clone()
}

impl Turn {
    fn handle(
        &mut self,
        event: LiveEvent,
        has_frame: bool,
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
                if has_frame {
                    self.marked = true;
                    emit(Event::Guide {
                        text: format!("{label} — {instruction}"),
                        rect: Some(rect),
                    });
                }
                return Some(gemini::reply(&id, has_frame));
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
    ready: &AtomicBool,
    emit: &mut impl FnMut(Event),
) -> Result<()> {
    let ws = timeout(Duration::from_secs(16), connect(request, &model))
        .await
        .map_err(|_| SETUP_ERROR)??;
    pump(ws, audio, frames, ready, emit).await
}

async fn pump(
    mut ws: Socket,
    mut audio: mpsc::Receiver<Audio>,
    mut frames: watch::Receiver<Frame>,
    ready: &AtomicBool,
    emit: &mut impl FnMut(Event),
) -> Result<()> {
    ready.store(true, Ordering::Release);
    emit(Event::Ready);
    // The first frame can be sent immediately. Subsequent changes coalesce
    // until the Gemini Live one-image-per-second budget is available again.
    let mut next_frame = Instant::now();
    let mut last_sent: Option<Instant> = None;
    let mut turn = Turn::default();
    loop {
        tokio::select! {
            result = receive(&mut ws) => {
                for event in result? {
                    if matches!(event, LiveEvent::GoAway) {
                        return Ok(());
                    }
                    let fresh = last_sent.is_some_and(|at| at.elapsed() < Duration::from_secs(3));
                    if let Some(reply) = turn.handle(event, fresh, emit) {
                        send(&mut ws, reply).await?;
                    }
                }
            },
            next = audio.recv() => {
                let Some((stamp, pcm)) = next else { return Ok(()) };
                if stamp.elapsed() < Duration::from_millis(320) {
                    send(&mut ws, gemini::audio(&pcm)?).await?;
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
                    if stamp.elapsed() < Duration::from_secs(2) {
                        send(&mut ws, gemini::jpeg(&data)?).await?;
                        last_sent = Some(stamp);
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
        assert!(!input.frame("before-setup"));
        input.ready.store(true, Ordering::Release);
        assert!(!input.audio(&[1]));
        assert!(!input.audio(&[0; 16002]));
        for i in 0..8 {
            assert!(input.audio(&[i, 0]));
        }
        assert!(!input.audio(&[9, 0]));
        assert_eq!(rx.try_recv().unwrap().1, vec![0, 0]);
        assert!(input.frame("old"));
        assert!(input.frame("new"));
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
        assert!(!copy.frame("after-stop"));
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
            .handle(guide, false, &mut |_| panic!("no frame"))
            .unwrap();
        assert_eq!(
            reply["toolResponse"]["functionResponses"][0]["response"]["accepted"],
            false
        );
        turn.handle(LiveEvent::Speech("old".into()), false, &mut |_| {});
        turn.handle(LiveEvent::Interrupted, false, &mut |e| {
            assert!(matches!(e, Event::Interrupted))
        });
        turn.handle(LiveEvent::Speech("new".into()), false, &mut |e| {
            assert!(matches!(e,Event::Transcript{text} if text=="new"))
        });
    }

    // No TLS exception in production. The local fake peer below starts after
    // a WebSocket upgrade and exercises only the post-upgrade protocol.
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
        pump(ws, rx, frames, &input.ready, &mut |e| match e {
            Event::Ready => {
                assert!(input.audio(&[1, 2]));
                assert!(input.frame("obsolete"));
                assert!(input.frame("data:image/jpeg;base64,/9j/2Q=="));
            }
            Event::Guide {
                rect: Some([20, 30, 80, 90]),
                ..
            } => marked = true,
            _ => panic!("unexpected event"),
        })
        .await
        .unwrap();
        assert!(marked);
        peer.await.unwrap();
    }
}
