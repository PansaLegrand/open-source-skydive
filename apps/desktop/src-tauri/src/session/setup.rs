//! A configuration test uses a fixed, text-only question. A failed test
//! changes neither the saved profile nor the active endpoint.
use super::*;
use crate::vault::Slot;
use std::io::Write;
use tauri::Manager;

const EXPIRED: &str = "Setup interrupted. Review the active settings.";
const BAD: &str =
    "Provide a valid HTTPS API endpoint (with model and API key) or loopback HTTP endpoint.";
#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Choice {
    TestSave { settings: Settings },
    Restore,
    Offline,
    Forget,
    SetAppNote { app: String, note: String },
}

fn profile(cfg: Settings) -> Answer<Settings> {
    let u = reqwest::Url::parse(cfg.base.trim()).map_err(|_| BAD)?;
    let local = matches!(u.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    let remote_https = u.scheme() == "https"
        && u.domain().is_some_and(|d| {
            let lower = d.to_ascii_lowercase();
            lower.contains('.') && !lower.ends_with(".invalid")
        })
        && !cfg.key.trim().is_empty();
    let local_loopback = u.scheme() == "http" && local && u.port().is_some();
    if !cfg.ready()
        || !(remote_https || local_loopback)
        || !u.username().is_empty()
        || u.password().is_some()
        || u.query().is_some()
        || u.fragment().is_some()
        || cfg.key.chars().any(char::is_control)
        || cfg.model.chars().any(char::is_control)
    {
        return Err(BAD);
    }
    Ok(cfg)
}

/// Restore a previously tested-and-saved OS Keychain planner profile on cold
/// app startup when no environment/dotenv planner configuration is active.
pub(crate) fn auto_restore_on_startup(rt: &Runtime) {
    if smoke_requested() || lock_session(rt).settings.ready() {
        return;
    }
    let Ok(Some(bytes)) = Slot::Planner.read() else {
        return;
    };
    let Ok(parsed) = serde_json::from_slice::<Settings>(&bytes) else {
        return;
    };
    let Ok(valid) = profile(parsed) else {
        return;
    };
    let mut s = lock_session(rt);
    if !s.settings.ready() {
        s.settings = Arc::new(valid);
    }
}

fn claim(rt: &Runtime, expected: u64) -> Answer<u64> {
    let mut s = lock_session(rt);
    if !s.current(expected)
        || s.voice.handsfree.is_some()
        || s.scope().is_some()
        || s.target.capture.is_some()
        || s.execution.in_flight.is_some()
        || smoke_requested()
    {
        return Err(EXPIRED);
    }
    s.begin_turn()
}

#[tauri::command]
pub async fn planner_profile(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, Runtime>,
    expected: u64,
    choice: Choice,
) -> Answer<SessionStatus> {
    check_main(&window)?;
    if let Choice::SetAppNote {
        app: target_app,
        note,
    } = choice
    {
        let (turn, snapshot) = {
            let mut s = lock_session(&state);
            if !s.current(expected)
                || s.voice.handsfree.is_some()
                || s.execution.in_flight.is_some()
                || s.execution.issuing
            {
                return Err(EXPIRED);
            }
            let turn = s.begin_turn()?;
            s.app_notes.set(&target_app, &note)?;
            (turn, s.app_notes.clone())
        };
        if !smoke_requested() {
            let path = super::app_notes::storage_path()
                .map(std::path::Path::to_path_buf)
                .or_else(|| {
                    app.path()
                        .app_local_data_dir()
                        .ok()
                        .map(|d| d.join("app-notes.json"))
                });
            if let Some(p) = path {
                tauri::async_runtime::spawn_blocking(move || snapshot.save_to_path(&p))
                    .await
                    .map_err(|_| EXPIRED)??;
            }
        }
        let s = lock_session(&state);
        if !s.current(turn) {
            return Err(EXPIRED);
        }
        return Ok(s.status());
    }
    let turn = claim(&state, expected)?;
    let rt = Arc::clone(&state);
    if matches!(choice, Choice::Offline) {
        return super::local::start(rt, turn).await;
    }
    let choice = if let Choice::TestSave { settings } = choice {
        let settings = profile(settings)?;
        let response = agent::test_connection(&settings).await?;
        if !response || !lock_session(&rt).current(turn) {
            return Err(
                "Planner test did not return the expected tool answer. No credentials saved.",
            );
        }
        Choice::TestSave { settings }
    } else {
        choice
    };
    tauri::async_runtime::spawn_blocking(move || {
        // Keychain can prompt. Never hold the session mutex across OS calls.
        if !lock_session(&rt).current(turn) {
            return Err(EXPIRED);
        }
        let next = match choice {
            Choice::Offline | Choice::SetAppNote { .. } => return Err(EXPIRED),
            Choice::TestSave { settings } => {
                let bytes = serde_json::to_vec(&settings).map_err(|_| BAD)?;
                Slot::Planner.save(&bytes)?;
                settings
            }
            Choice::Restore => {
                let bytes = Slot::Planner
                    .read()?
                    .ok_or("No saved planner connection.")?;
                profile(serde_json::from_slice(&bytes).map_err(|_| BAD)?)?
            }
            Choice::Forget => {
                Slot::Planner.remove()?;
                Settings::default()
            }
        };
        let mut s = lock_session(&rt);
        if !s.current(turn) {
            return Err(EXPIRED);
        }
        s.local = None;
        s.settings = Arc::new(next);
        s.history.clear();
        Ok(s.status())
    })
    .await
    .map_err(|_| EXPIRED)?
}

#[tauri::command]
pub async fn install_voice(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, Runtime>,
    expected: u64,
) -> Answer<SessionStatus> {
    check_main(&window)?;
    let turn = claim(&state, expected)?;
    let dir = app
        .path()
        .app_local_data_dir()
        .map_err(|_| EXPIRED)?
        .join("voice");
    std::fs::create_dir_all(&dir).map_err(|_| "Cannot prepare voice folder.")?;
    let destination = dir.join("ggml-base.bin");
    if destination.try_exists().map_err(|_| EXPIRED)? {
        let copy = destination.clone();
        tauri::async_runtime::spawn_blocking(move || skydive_local_asr::verify_install(&copy))
            .await
            .map_err(|_| EXPIRED)??;
    } else {
        let mut file = tempfile::NamedTempFile::new_in(&dir).map_err(|_| EXPIRED)?;
        let mut download=reqwest::Client::builder().https_only(true).redirect(reqwest::redirect::Policy::limited(6))
            .timeout(Duration::from_secs(600)).build().map_err(|_|EXPIRED)?
            .get("https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-base.bin")
            .send().await.map_err(|_|"Voice model server unavailable.")?.error_for_status().map_err(|_|"Voice download failed.")?;
        let mut received = 0;
        while let Some(chunk) = download
            .chunk()
            .await
            .map_err(|_| "Voice download interrupted.")?
        {
            received += chunk.len();
            if received > skydive_local_asr::MODEL_BYTES || !lock_session(&state).current(turn) {
                return Err(EXPIRED);
            }
            file.write_all(&chunk)
                .map_err(|_| "Not enough disk space.")?;
        }
        let rt = Arc::clone(&state);
        tauri::async_runtime::spawn_blocking(move || {
            file.as_file().sync_all().map_err(|_| EXPIRED)?;
            skydive_local_asr::verify_install(file.path())?;
            if !lock_session(&rt).current(turn) {
                return Err(EXPIRED);
            }
            file.persist_noclobber(destination)
                .map_err(|_| "A model already exists. Nothing was replaced.")?;
            Ok::<_, &'static str>(())
        })
        .await
        .map_err(|_| EXPIRED)??;
    }
    let s = lock_session(&state);
    if !s.current(turn) {
        return Err(EXPIRED);
    }
    Ok(s.status())
}

#[cfg(test)]
#[test]
fn credential_test_never_uses_an_untrusted_destination() {
    for url in [
        "http://kie.ai",
        "https://kie.ai.invalid",
        "https://kie.ai@other.invalid",
        "https://other.invalid",
        "http://127.0.0.1",
        "http://192.168.1.10:11434/v1",
    ] {
        assert!(profile(Settings {
            base: url.into(),
            model: "test".into(),
            key: "synthetic".into(),
            ..Default::default()
        })
        .is_err());
    }
    for url in [
        "https://kie.ai",
        "https://api.kie.ai/v1",
        "https://api.openai.com/v1",
        "https://openrouter.ai/api/v1",
        "https://generativelanguage.googleapis.com/v1beta/openai",
        "https://api.deepseek.com/v1",
    ] {
        assert!(profile(Settings {
            base: url.into(),
            model: "test".into(),
            key: "synthetic".into(),
            ..Default::default()
        })
        .is_ok());
    }
    // Remote HTTPS requires a non-empty API key, whereas local loopback with port allows empty key.
    assert!(profile(Settings {
        base: "https://api.openai.com/v1".into(),
        model: "gpt-5".into(),
        key: String::new(),
        ..Default::default()
    })
    .is_err());
    assert!(profile(Settings {
        base: "http://127.0.0.1:11434/v1".into(),
        model: "qwen2.5-vl".into(),
        key: String::new(),
        ..Default::default()
    })
    .is_ok());
}
