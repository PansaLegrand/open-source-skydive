//! Mac opt-in test adapter. The only source is the current synthetic draft.
//! Nothing from an observed window is used for planning. All application
//! operations require a new permit, stable identity and readback.
use super::*;
use sha2::{Digest, Sha256};
use skydive_controller::{ActionPolicy, RiskTier};
use std::{
    fs,
    io::BufReader,
    path::{Path, PathBuf},
    process::{Child, ChildStdout, Command, Stdio},
};
const FAILED: &str = "Keynote operation unavailable or unverified. Inspect the disposable trial.";
const SCOPE: &str = "Only a title size on the selected page may be mirrored.";

struct Bridge {
    child: Child,
    output: BufReader<ChildStdout>,
    // Keep the new source and any partially saved output for inspection.
    root: PathBuf,
}
impl Drop for Bridge {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_file(self.root.join("Trial"));
    }
}

fn command(program: &Path) -> Command {
    let mut c = Command::new(program);
    c.env_clear().env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin");
    for name in ["HOME", "USER", "LANG", "TMPDIR", "DEVELOPER_DIR"] {
        if let Some(v) = std::env::var_os(name) {
            c.env(name, v);
        }
    }
    c
}

impl Bridge {
    fn start() -> Answer<Self> {
        if std::env::var("SKY_PRESENT_KEYNOTE").as_deref() != Ok("1")
            || std::env::var_os("CI").is_some()
        {
            return Err(FAILED);
        }
        let dir = tempfile::Builder::new()
            .prefix("skydive-keynote-")
            .tempdir()
            .map_err(|_| FAILED)?;
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).map_err(|_| FAILED)?;
        let bin = dir.path().join("Trial");
        let sources =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../benchmarks/presentation/keynote");
        let compiled = command(Path::new("/usr/bin/xcrun"))
            .current_dir(sources)
            .args([
                "swiftc",
                "-swift-version",
                "5",
                "Safety.swift",
                "Deck.swift",
                "main.swift",
                "-o",
            ])
            .arg(&bin)
            .status()
            .map_err(|_| FAILED)?;
        if !compiled.success() {
            return Err(FAILED);
        }
        let mut child = command(&bin)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| FAILED)?;
        let output = BufReader::new(child.stdout.take().ok_or(FAILED)?);
        let root = dir.keep();
        Ok(Self {
            child,
            output,
            root,
        })
    }
    fn call(&mut self, op: &Value) -> Answer<Value> {
        let input = self.child.stdin.as_mut().ok_or(FAILED)?;
        writeln!(input, "{op}")
            .and_then(|_| input.flush())
            .map_err(|_| FAILED)?;
        let mut line = String::new();
        if self.output.read_line(&mut line).map_err(|_| FAILED)? == 0 {
            return Err("Keynote helper exited before replying.");
        }
        if line.len() > 65536 {
            return Err(FAILED);
        }
        let row: Value = serde_json::from_str(&line).map_err(|_| FAILED)?;
        // Status codes and aggregate counts only. Never print titles or paths.
        println!(
            "KEYNOTE {}",
            json!({"action":op["op"],"ok":row["ok"],"status":row["status"],"attempted":row["attempted"],"automation":row["automation"],"axNodes":row["axNodes"],"writableFonts":row["writableFonts"],"revision":row["revision"]})
        );
        Ok(row)
    }
    fn inspect(&mut self, started: bool) -> Answer<Value> {
        let check = if started {
            json!({"op":"inspect"})
        } else {
            json!({"op":"preflight"})
        };
        let obs = self.call(&check)?;
        if obs["ok"] != true || obs["attempted"] != false {
            return Err(FAILED);
        }
        Ok(obs)
    }
    fn dispatch(&mut self, permit: ActionPermit<Operation>) -> Answer<Value> {
        let id = permit.id();
        let mut request = permit.into_operation().0;
        request["permit"] = json!(id);
        self.call(&request)
    }
}
struct Operation(Value);
impl ActionPolicy for Operation {
    fn risk_tier(&self) -> RiskTier {
        match self.0["op"].as_str() {
            Some("open" | "select" | "size" | "export" | "save" | "close") => RiskTier::Bounded,
            _ => RiskTier::Consequential,
        }
    }
}

fn identity(v: &Value) -> Answer<View> {
    Ok(View {
        window: v["window"].as_u64().unwrap_or_default(),
        revision: v["revision"].as_u64().ok_or(FAILED)?,
        target: hash_str(
            &json!([
                v["document"],
                v["pid"],
                v["selected"],
                v["titles"],
                v["sizes"]
            ])
            .to_string(),
        ),
    })
}

fn title(page: &Value) -> Answer<&Value> {
    page["objects"]
        .as_array()
        .and_then(|objects| objects.iter().find(|o| o["kind"] == "title"))
        .ok_or(SCOPE)
}
fn sizes(v: &Value) -> Answer<Vec<f64>> {
    let values = v["sizes"].as_array().ok_or(FAILED)?;
    values
        .iter()
        .map(|n| {
            n.as_f64()
                .filter(|p| p.is_finite() && *p > 0.)
                .ok_or(FAILED)
        })
        .collect()
}

pub(super) struct Mirror {
    bridge: Bridge,
    kernel: Controller,
    observation: Value,
    state: Value,
    titles: Vec<String>,
    until: Instant,
}
impl Mirror {
    pub(super) fn open(state: Value, valid: &dyn Fn() -> bool) -> Answer<Self> {
        publish::view(&state)?;
        let mut bridge = Bridge::start()?;

        let titles = state["pages"]
            .as_array()
            .ok_or(SCOPE)?
            .iter()
            .map(|page| {
                title(page)?["text"]
                    .as_str()
                    .map(str::to_owned)
                    .ok_or(SCOPE)
            })
            .collect::<Answer<Vec<_>>>()?;
        let data = export::encode(&state)?;
        let mut uuid = [0u8; 16];
        getrandom::fill(&mut uuid).map_err(|_| FAILED)?;
        let hex = format!("{:032x}", u128::from_be_bytes(uuid));
        let path = bridge.root.join(format!(
            "Skydive-{}-{}-{}-{}-{}.pptx",
            &hex[..8],
            &hex[8..12],
            &hex[12..16],
            &hex[16..20],
            &hex[20..]
        ));
        let sha256 = Sha256::digest(&data)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        let mut f = fs::File::create_new(&path).map_err(|_| FAILED)?;
        f.write_all(&data)
            .and_then(|_| f.sync_all())
            .map_err(|_| FAILED)?;
        drop(f);
        let before = bridge.inspect(false)?;
        let mut result = Self {
            bridge,
            kernel: Controller::default(),
            observation: before,
            state,
            titles,
            until: Instant::now() + Duration::from_secs(180),
        };
        result.issue(
            json!({"op":"open","source":path,"sha256":sha256,"titles":result.titles}),
            valid,
        )?;
        // Editing an unsaved import can autosave to a synced directory.
        // Bind an exclusive local document before the first title change.
        result.issue(json!({"op":"save"}), valid)?;
        let selected = result.state["pages"]
            .as_array()
            .ok_or(SCOPE)?
            .iter()
            .position(|p| p["id"] == result.state["selected"])
            .ok_or(SCOPE)?
            + 1;
        if result.observation["selected"] != selected {
            result.issue(json!({"op":"select","slide":selected}), valid)?;
        }
        Ok(result)
    }
    fn issue(&mut self, mut command: Value, valid: &dyn Fn() -> bool) -> Answer<()> {
        let is_open = command["op"] == "open";
        let closing = command["op"] == "close";
        let selection = if command["op"] == "select" {
            command["slide"].clone()
        } else {
            self.observation["selected"].clone()
        };
        if command["op"] == "size" && command["slide"] != selection {
            return Err(SCOPE);
        }
        let before = identity(&self.observation)?;
        let mut expected = if is_open {
            vec![]
        } else {
            sizes(&self.observation)?
        };
        if !is_open {
            for field in ["pid", "window", "document"] {
                command[field] = self.observation[field].clone();
            }
            if command["op"] == "size" {
                let i = command["slide"]
                    .as_u64()
                    .and_then(|n| n.checked_sub(1))
                    .ok_or(SCOPE)?;
                *expected.get_mut(i as usize).ok_or(SCOPE)? =
                    command["points"].as_f64().ok_or(SCOPE)?;
            }
        }
        command["revision"] = json!(before.revision);
        let id = self.kernel.last_id() + 1;
        let ticket = self
            .kernel
            .arm_action(id, Mode::Act, before, 1, Operation(command))
            .ok_or(FAILED)?;
        let fresh = self.bridge.inspect(!is_open)?;
        if !valid() || Instant::now() >= self.until || fresh != self.observation {
            return Err(FAILED);
        }
        let permit = self
            .kernel
            .authorize(ticket, identity(&fresh)?)
            .map_err(|_| FAILED)?;
        if !valid() {
            return Err(FAILED);
        }
        let after = self.bridge.dispatch(permit)?;
        let mut confirmed = after["ok"] == true
            && after["attempted"] == true
            && after["revision"] == before.revision + 1;
        if closing {
            confirmed &= after["status"] == "closed";
        } else if confirmed {
            let post = self.bridge.inspect(true)?;
            let actual = sizes(&post)?;
            confirmed = identity(&post)? == identity(&after)?
                && post["titles"] == json!(self.titles)
                && actual.len() == self.titles.len()
                && (is_open
                    || (actual == expected
                        && post["selected"] == selection
                        && ["pid", "window", "document"]
                            .iter()
                            .all(|k| post[*k] == fresh[*k])));
            self.observation = post;
        }
        let decision = self.kernel.observe(
            id,
            View {
                revision: before.revision + 1,
                ..before
            },
            confirmed.then_some(1),
        );
        if decision != Decision::Verified || !valid() {
            return Err(FAILED);
        }
        Ok(())
    }
    pub(super) fn sync(&mut self, state: Value, valid: &dyn Fn() -> bool) -> Answer<()> {
        // A projection cannot smuggle in any other object or bystander edit.
        let page = state["pages"]
            .as_array()
            .ok_or(SCOPE)?
            .iter()
            .position(|p| p["id"] == state["selected"])
            .ok_or(SCOPE)?;
        let mut changed = self.state.clone();
        let items = changed["pages"][page]["objects"]
            .as_array_mut()
            .ok_or(SCOPE)?;
        let target = items
            .iter_mut()
            .find(|o| o["kind"] == "title")
            .ok_or(SCOPE)?;
        let next = &title(&state["pages"][page])?["points"];
        let delta = next.as_f64().ok_or(SCOPE)? - target["points"].as_f64().ok_or(SCOPE)?;
        target["points"] = next.clone();
        changed["revision"] = json!(self.state["revision"].as_u64().ok_or(SCOPE)? + 1);
        if state != changed || delta == 0. {
            return Err(SCOPE);
        }
        let points = sizes(&self.observation)?[page] + delta;
        self.issue(json!({"op":"size","slide":page+1,"points":points}), valid)?;
        self.state = state;
        Ok(())
    }
    pub(super) fn receipt(&self) -> Value {
        json!({"verified":true,"sizes":self.observation["sizes"],"selected":self.observation["selected"]})
    }
    pub(super) fn complete(mut self, state: &Value, valid: &dyn Fn() -> bool) -> Answer<Value> {
        if state != &self.state {
            return Err(SCOPE);
        }
        self.issue(json!({"op":"export"}), valid)?;
        self.issue(json!({"op":"close"}), valid)?;
        Ok(
            json!({"verified":true,"folder":self.bridge.root.file_name().and_then(|n|n.to_str()).ok_or(FAILED)?}),
        )
    }
}
