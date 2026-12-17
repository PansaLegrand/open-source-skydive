//! A reviewed draft can only be published into a freshly allocated,
//! host-owned output directory. No input path or filename comes from Pi.
use super::*;
use skydive_controller::{ActionPolicy, RiskTier};
use std::{fs, path::Path};

struct NewFile {
    snapshot: Value,
}
impl ActionPolicy for NewFile {
    fn risk_tier(&self) -> RiskTier {
        RiskTier::Bounded
    }
}
#[derive(Default)]
pub(super) struct Writer {
    controller: Controller,
    last: Option<u64>,
}
pub(super) fn view(state: &Value) -> Answer<View> {
    if state["unresolved"] != false
        || state["pending"] != 0
        || state["paused"] != false
        || state["pages"].as_array().is_none_or(Vec::is_empty)
    {
        return Err("Finish the remaining pages before export.");
    }
    Ok(View {
        window: 1,
        target: hash_str(&state.to_string()),
        revision: state["revision"].as_u64().ok_or(BAD)?,
    })
}
fn publish(ticket: ActionPermit<NewFile>) -> Answer<String> {
    const FAIL: &str = "Publication incomplete. Inspect the local run.";
    let state = ticket.into_operation().snapshot;
    let data = export::encode(&state)?;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../local-results/presentation");
    fs::create_dir_all(&dir).map_err(|_| FAIL)?;
    let root = tempfile::Builder::new()
        .prefix("deck-")
        .tempdir_in(dir)
        .map_err(|_| FAIL)?
        .keep();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).map_err(|_| FAIL)?;
    }
    let name = root
        .file_name()
        .and_then(|v| v.to_str())
        .ok_or(FAIL)?
        .to_owned();
    let file = root.join("Review.pptx");
    let mut output = fs::File::create_new(&file).map_err(|_| FAIL)?;
    output
        .write_all(&data)
        .and_then(|_| output.sync_all())
        .map_err(|_| FAIL)?;
    drop(output);
    if fs::read(file).map_err(|_| FAIL)? != data {
        return Err(FAIL);
    }
    Ok(name)
}

impl Writer {
    pub(super) fn save(&mut self, engine: &Engine, revision: u64) -> Answer<Value> {
        let snapshot = engine.snapshot();
        let before = view(&snapshot)?;
        if before.revision != revision || self.last == Some(revision) {
            return Err(BAD);
        }
        let id = self.controller.last_id() + 1;
        let armed = self
            .controller
            .arm_action(id, Mode::Act, before, 1, NewFile { snapshot })
            .ok_or(BAD)?;
        let fresh = view(&engine.snapshot())?;
        let ticket = self
            .controller
            .authorize(armed, fresh)
            .map_err(|d| d.as_str())?;
        let receipt = publish(ticket);
        let verdict = self.controller.observe(
            id,
            View {
                revision: revision + 1,
                ..fresh
            },
            receipt.is_ok().then_some(1),
        );
        if verdict != Decision::Verified {
            return Err("Export uncertain. Do not repeat the save.");
        }
        self.last = Some(revision);
        Ok(json!({"folder":receipt?,"revision":revision}))
    }
}

#[test]
fn no_empty_stale_paused_or_unresolved_publications() {
    assert!(Writer::default().save(&Engine::default(), 0).is_err());
    let data = json!({"pages":[{}],"revision":1,"paused":false,"unresolved":false,"pending":0});
    for (k, v) in [
        ("pending", json!(2)),
        ("paused", json!(true)),
        ("unresolved", json!(true)),
        ("revision", Value::Null),
    ] {
        let mut bad = data.clone();
        bad[k] = v;
        assert!(view(&bad).is_err());
    }
}
