//! Private, inherited Chrome pipe. No listening port, extensions, personal
//! profile, inherited provider environment or browser-side IPC to the host.
use super::*;
use std::{
    io::{BufRead, BufReader, Read, Write},
    os::unix::{io::AsRawFd, net::UnixStream, process::CommandExt},
    process::{Child, Command, Stdio},
};

pub(super) const BIN: &str = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
const LOST: &str = "Lost contact with the separate Chrome window. Check it before retrying.";
pub(super) struct Pipe {
    child: Child,
    _profile: tempfile::TempDir,
    writer: UnixStream,
    reader: BufReader<UnixStream>,
    seq: u64,
    session: Option<String>,
    target: String,
    headless: bool,
}
impl Pipe {
    pub fn launch(headless: bool, current: &dyn Fn() -> bool) -> Result<Self> {
        let profile = tempfile::Builder::new()
            .prefix("skydive-search-")
            .tempdir()
            .map_err(|_| LOST)?;
        let (writer, input) = UnixStream::pair().map_err(|_| LOST)?;
        let (output, reader) = UnixStream::pair().map_err(|_| LOST)?;
        let timeout = Some(Duration::from_secs(4));
        writer.set_write_timeout(timeout).map_err(|_| LOST)?;
        reader.set_read_timeout(timeout).map_err(|_| LOST)?;
        let mut cmd = Command::new(BIN);
        cmd.env_clear()
            .arg(format!("--user-data-dir={}", profile.path().display()))
            .args([
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-background-networking",
                "--disable-sync",
                "--disable-extensions",
                "--disable-background-mode",
                "--disable-component-update",
                "--disable-default-apps",
                "--disable-notifications",
                "--password-store=basic",
                "--use-mock-keychain",
                "--remote-debugging-pipe",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if headless {
            cmd.arg("--headless").arg("--mute-audio");
        }
        cmd.arg("about:blank");
        for key in ["HOME", "TMPDIR", "LANG", "USER", "PATH"] {
            if let Some(v) = std::env::var_os(key) {
                cmd.env(key, v);
            }
        }
        // Reserve sources above both destination descriptors. Only async
        // signal safe syscalls in the child. The original FDs are CLOEXEC.
        unsafe {
            cmd.pre_exec(move || {
                let a = libc::fcntl(input.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 5);
                let b = libc::fcntl(output.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 5);
                if a < 0 || b < 0 || libc::dup2(a, 3) < 0 || libc::dup2(b, 4) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        if !current() {
            return Err(CHANGED);
        }
        let child = cmd
            .spawn()
            .map_err(|_| "Separate Chrome window unavailable.")?;
        let mut this = Self {
            child,
            _profile: profile,
            writer,
            reader: BufReader::new(reader),
            seq: 0,
            session: None,
            target: String::new(),
            headless,
        };
        this.call("Browser.setDownloadBehavior", json!({"behavior":"deny"}))?;
        let start = Instant::now();
        loop {
            if let Ok((target, url)) = this.page() {
                if url == "about:blank" {
                    let result = this.call(
                        "Target.attachToTarget",
                        json!({"targetId":target,"flatten":true}),
                    )?;
                    this.session = Some(result["sessionId"].as_str().ok_or(LOST)?.into());
                    this.target = target;
                    if !current() {
                        return Err(CHANGED);
                    }
                    this.bring_to_front(current);
                    return Ok(this);
                }
            }
            if start.elapsed() > Duration::from_secs(5) {
                return Err(LOST);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    pub fn bring_to_front(&mut self, current: &dyn Fn() -> bool) {
        let _ = self.call("Page.bringToFront", json!({}));
        if self.headless || !current() {
            return;
        }
        unsafe extern "C" {
            fn skydive_focus_existing(
                pid: i32,
                context: *const std::ffi::c_void,
                current: extern "C" fn(*const std::ffi::c_void) -> bool,
            ) -> bool;
        }
        extern "C" fn still_active(data: *const std::ffi::c_void) -> bool {
            let f = unsafe { *data.cast::<&dyn Fn() -> bool>() };
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or(false)
        }
        let check: &dyn Fn() -> bool = current;
        let focused = unsafe {
            skydive_focus_existing(
                self.child.id() as i32,
                (&raw const check).cast(),
                still_active,
            )
        };
        if !focused && current() {
            crate::macos::focus_pid(self.child.id());
        }
    }
    pub fn pid(&self) -> u32 {
        self.child.id()
    }
    pub fn id(&self) -> u64 {
        self.child.id().into()
    }
    fn page(&mut self) -> Result<(String, String)> {
        let result = self.call("Target.getTargets", json!({}))?;
        let mut tabs = result["targetInfos"]
            .as_array()
            .ok_or(LOST)?
            .iter()
            .filter(|t| t["type"] == "page");
        let tab = tabs.next().ok_or(CHANGED)?;
        if tabs.next().is_some() {
            return Err(CHANGED);
        }
        Ok((
            tab["targetId"].as_str().ok_or(LOST)?.into(),
            tab["url"].as_str().ok_or(LOST)?.into(),
        ))
    }
    pub fn same_tab(&mut self) -> Result<()> {
        (self.page()?.0 == self.target).then_some(()).ok_or(CHANGED)
    }
    pub fn call(&mut self, method: &'static str, params: Value) -> Result<Value> {
        self.seq += 1;
        let mut msg = json!({"id":self.seq,"method":method,"params":params});
        if !method.starts_with("Target.") && !method.starts_with("Browser.") {
            msg["sessionId"] = json!(self.session.as_ref().ok_or(LOST)?);
        }
        write!(self.writer, "{msg}\0").map_err(|_| LOST)?;
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            let mut line = Vec::new();
            self.reader
                .by_ref()
                .take(1_000_000)
                .read_until(0, &mut line)
                .map_err(|_| LOST)?;
            if line.pop() != Some(0) {
                return Err(LOST);
            }
            let mut answer: Value = serde_json::from_slice(&line).map_err(|_| LOST)?;
            if answer["id"] == self.seq {
                if answer.get("error").is_some() {
                    return Err(CHANGED);
                }
                return Ok(answer["result"].take());
            }
        }
        Err(LOST)
    }
    pub fn hand_back(mut self) {
        // Chrome closes when the pipe is dropped. Leave the window usable
        // until its owner closes it. Never send another command.
        std::thread::spawn(move || {
            let _ = self.child.wait();
        });
    }
}
impl Drop for Pipe {
    fn drop(&mut self) {
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
