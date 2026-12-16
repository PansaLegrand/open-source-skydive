//! Explicit offline selection. Only a build-pinned local llama.cpp binary,
//! model and optional projector. No installer URL, shell, PATH or remote fallback.
use super::*;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
};

const MISSING: &str =
    "This build needs a verified llama-server and local GGUF model. No provider was contacted.";
const FAILED: &str = "The local model did not start or could not use the required tools.";
pub(super) struct Worker {
    child: Child,
    _key: tempfile::NamedTempFile,
    pub(super) vision: bool,
}
impl Worker {
    pub(super) fn alive(&mut self) -> bool {
        self.child.try_wait().is_ok_and(|result| result.is_none())
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
fn verified(
    root: &Path,
    file: &str,
    expected: Option<&str>,
    active: &impl Fn() -> bool,
) -> Answer<PathBuf> {
    let pin = expected
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or(MISSING)?;
    let path = root.join(file);
    if !root.is_absolute()
        || !fs::symlink_metadata(&path).is_ok_and(|m| m.is_file())
        || path.canonicalize().ok().as_ref() != Some(&path)
    {
        return Err(MISSING);
    }
    let mut reader = fs::File::open(&path).map_err(|_| MISSING)?;
    let mut sha = Sha256::new();
    let mut buf = vec![0; 256 * 1024];
    loop {
        if !active() {
            return Err(FAILED);
        }
        let n = reader.read(&mut buf).map_err(|_| MISSING)?;
        if n == 0 {
            break;
        }
        sha.update(&buf[..n]);
    }
    let hash = sha
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    if hash != pin {
        return Err(MISSING);
    }
    Ok(path)
}

fn spawn(active: impl Fn() -> bool) -> Answer<(Worker, Settings)> {
    let exe = std::env::current_exe().map_err(|_| MISSING)?;
    let root = exe
        .parent()
        .ok_or(MISSING)?
        .join("offline")
        .canonicalize()
        .map_err(|_| MISSING)?;
    let binary = verified(
        &root,
        if cfg!(windows) {
            "llama-server.exe"
        } else {
            "llama-server"
        },
        option_env!("SKY_SERVER_SHA256"),
        &active,
    )?;
    let weights = verified(&root, "model.gguf", option_env!("SKY_GGUF_SHA256"), &active)?;
    let vision = option_env!("SKY_PROJECTOR_SHA256")
        .map(|pin| verified(&root, "mmproj.gguf", Some(pin), &active))
        .transpose()?;
    let socket = TcpListener::bind(("127.0.0.1", 0)).map_err(|_| FAILED)?;
    let port = socket.local_addr().map_err(|_| FAILED)?.port();
    let mut secret = [0u8; 32];
    getrandom::fill(&mut secret).map_err(|_| FAILED)?;
    let key = secret
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let mut file = tempfile::NamedTempFile::new().map_err(|_| FAILED)?;
    writeln!(file, "{key}").map_err(|_| FAILED)?;
    file.flush().map_err(|_| FAILED)?;
    let mut cmd = Command::new(binary);
    cmd.env_clear()
        .current_dir(&root)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .args([
            "--host",
            "127.0.0.1",
            "--port",
            &port.to_string(),
            "--alias",
            "skydive-local",
            "--jinja",
            "--api-key-file",
        ])
        .arg(file.path())
        .arg("--model")
        .arg(weights);
    #[cfg(windows)]
    if let Some(system) = std::env::var_os("SystemRoot") {
        cmd.env("SystemRoot", system);
    }
    if let Some(ref projector) = vision {
        cmd.arg("--mmproj").arg(projector);
    }
    if !active() {
        return Err(FAILED);
    }
    drop(socket);
    let child = cmd.spawn().map_err(|_| FAILED)?;
    Ok((
        Worker {
            child,
            _key: file,
            vision: vision.is_some(),
        },
        Settings {
            protocol: agent::Protocol::Chat,
            model: "skydive-local".into(),
            base: format!("http://127.0.0.1:{port}/v1"),
            key,
        },
    ))
}

pub(super) async fn start(rt: Runtime, turn: u64) -> Answer<SessionStatus> {
    let owner = rt.clone();
    let (mut worker, cfg) =
        tauri::async_runtime::spawn_blocking(move || spawn(|| lock_session(&owner).current(turn)))
            .await
            .map_err(|_| FAILED)??;
    let http = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(1))
        .build()
        .map_err(|_| FAILED)?;
    let deadline = Instant::now() + Duration::from_secs(90);
    loop {
        if !lock_session(&rt).current(turn) || !worker.alive() || Instant::now() > deadline {
            return Err(FAILED);
        }
        if http
            .get(format!("{}/health", cfg.base.trim_end_matches("/v1")))
            .send()
            .await
            .is_ok_and(|r| r.status().is_success())
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    if !worker.alive() || !agent::test_connection(&cfg).await? || !worker.alive() {
        return Err(FAILED);
    }
    let mut s = lock_session(&rt);
    if !s.current(turn) {
        return Err(FAILED);
    }
    s.local = Some(worker);
    s.settings = Arc::new(cfg);
    s.history.clear();
    Ok(s.status())
}

#[cfg(test)]
#[test]
fn offline_artifacts_are_pinned_before_launch_and_cancellable() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().canonicalize().unwrap();
    fs::write(path.join("model"), b"abc").unwrap();
    let pin = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    assert!(verified(&path, "model", Some(pin), &|| true).is_ok());
    assert!(verified(&path, "model", Some(pin), &|| false).is_err());
    assert!(verified(&path, "model", None, &|| true).is_err());
    fs::write(path.join("model"), b"corrupt").unwrap();
    assert!(verified(&path, "model", Some(pin), &|| true).is_err());
}
