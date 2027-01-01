//! Follows AI coding agents, so the pet can react to what they are doing. Two ways in, as in agentwatch.js and main.js:
//! - Claude Code writes every step of a session to a file; we look at the newest entry of the live ones, only to learn what
//!   kind of step it is. Nothing from the files is kept or sent anywhere.
//! - Any other tool can POST to http://127.0.0.1:47321/<status>?agent=<name>.
use serde_json::Value;
use std::{
    collections::HashMap,
    env, fs,
    io::{Read, Seek, SeekFrom, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{atomic::{AtomicBool, Ordering::Relaxed}, mpsc::Sender, Arc},
    thread::{sleep, spawn},
    time::{Duration, Instant, SystemTime},
};

/// What an agent is doing, and its short name ("" when it did not say).
pub type Ping = (String, String);

// ---- Claude Code's session files ----

const RECENT: Duration = Duration::from_secs(30 * 60); // a session untouched for this long is not watched
const ACTIVE: Duration = Duration::from_secs(5 * 60); // a model turn can be silent a while; after this, assume it stopped
const FRESH: Duration = Duration::from_secs(30); // only announce "done" for a turn that ended just now
const SCAN: Duration = Duration::from_secs(20); // how often the folder is searched for new sessions

fn active(s: &str) -> bool { matches!(s, "thinking" | "tool" | "writing") }

/// The state a session entry puts the session in, or None for entries that say nothing (titles, links, snapshots).
fn classify(e: &Value) -> Option<&'static str> {
    let m = &e["message"];
    let last = m["content"].as_array().and_then(|c| c.last());
    match e["type"].as_str()? {
        "user" => {
            // an interrupted turn, or the output of a slash command like /model, is not a model turn starting
            let text = m["content"].as_str().or_else(|| last?["text"].as_str()).unwrap_or("");
            Some(if text.starts_with("[Request interrupted") || text.starts_with("<local-command-stdout") { "idle" } else { "thinking" })
        }
        "assistant" => Some(match last.map_or(Some("text"), |l| l["type"].as_str()) {
            Some("tool_use") => "tool",
            Some("text") => if m["stop_reason"].as_str().is_some_and(|r| r != "tool_use") { "done" } else { "writing" },
            _ => "thinking",
        }),
        _ => None,
    }
}

/// The last complete entry of a file that says something, reading only its tail (session files get huge).
fn last_state(file: &Path, size: u64) -> Option<&'static str> {
    let mut f = fs::File::open(file).ok()?;
    for chunk in [256 * 1024, 4 * 1024 * 1024] {
        let len = size.min(chunk);
        let mut buf = vec![0; len as usize];
        f.seek(SeekFrom::Start(size - len)).ok()?;
        f.read_exact(&mut buf).ok()?;
        // text after the last newline is a line still being written; the first line may be cut off, and then is not JSON
        let found = buf.rsplit(|b| *b == b'\n').skip(1).find_map(|l| classify(&serde_json::from_slice(l).ok()?));
        if found.is_some() || len == size { return found; }
    }
    None
}

struct Session { mtime: SystemTime, size: u64, state: &'static str }
struct Watch { root: PathBuf, files: HashMap<PathBuf, Session>, scanned: Option<Instant>, seeded: bool, shown: &'static str }

impl Watch {
    fn scan(&mut self, now: SystemTime) {
        self.scanned = Some(Instant::now());
        let mut keep = HashMap::new();
        for dir in fs::read_dir(&self.root).into_iter().flatten().flatten() {
            for f in fs::read_dir(dir.path()).into_iter().flatten().flatten() {
                let path = f.path();
                if path.extension().is_none_or(|e| e != "jsonl") { continue; }
                let Ok(at) = fs::metadata(&path).and_then(|m| m.modified()) else { continue };
                if now.duration_since(at).is_ok_and(|d| d >= RECENT) { continue; }
                let known = self.files.remove(&path).unwrap_or(Session { mtime: SystemTime::UNIX_EPOCH, size: 0, state: "" });
                keep.insert(path, known);
            }
        }
        self.files = keep;
    }

    /// What to tell the pet, when that changed.
    fn tick(&mut self, now: SystemTime) -> Option<&'static str> {
        if self.scanned.is_none_or(|t| t.elapsed() > SCAN) { self.scan(now); }
        let age = |t: SystemTime| now.duration_since(t).unwrap_or_default();
        let (mut done, mut current) = (false, None::<(SystemTime, &'static str)>);
        self.files.retain(|path, s| {
            let Ok((mtime, size)) = fs::metadata(path).and_then(|m| Ok((m.modified()?, m.len()))) else { return false };
            if (mtime, size) != (s.mtime, s.size) {
                if let Some(state) = last_state(path, size) {
                    if self.seeded && state == "done" && active(s.state) && age(mtime) < FRESH { done = true; }
                    s.state = state;
                }
                (s.mtime, s.size) = (mtime, size);
            }
            if active(s.state) && age(mtime) < ACTIVE && current.is_none_or(|c| mtime > c.0) { current = Some((mtime, s.state)); }
            true
        });
        self.seeded = true;
        let next = current.map_or("idle", |c| c.1);
        if done { self.shown = if current.is_some() { "done" } else { "idle" }; return Some("done"); } // with another session still busy, say so again next time
        if next == self.shown { return None; }
        self.shown = next;
        Some(next)
    }
}

/// Follows Claude Code until dropped.
pub struct Follow(Arc<AtomicBool>);
impl Follow {
    pub fn start(tx: Sender<Ping>) -> Self {
        let on = Arc::new(AtomicBool::new(true));
        let mine = on.clone();
        spawn(move || {
            let home = env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env::var_os("USERPROFILE").unwrap_or_default()).join(".claude"));
            let mut w = Watch { root: home.join("projects"), files: HashMap::new(), scanned: None, seeded: false, shown: "idle" };
            while mine.load(Relaxed) {
                if let Some(s) = w.tick(SystemTime::now()) { if tx.send((s.into(), "claude".into())).is_err() { return; } }
                sleep(Duration::from_millis(1500));
            }
            if w.shown != "idle" { let _ = tx.send(("idle".into(), "claude".into())); }
        });
        Follow(on)
    }
}
impl Drop for Follow { fn drop(&mut self) { self.0.store(false, Relaxed); } }

// ---- the local address other tools can ping ----

/// What a request asks for, or the HTTP status to refuse it with.
fn parse(request: &str) -> Result<Ping, u16> {
    let mut lines = request.split("\r\n");
    let mut first = lines.next().unwrap_or("").split(' ');
    let (method, url) = (first.next().unwrap_or(""), first.next().unwrap_or(""));
    // Browsers attach an Origin header to cross-site requests; curl and agent hooks do not.
    // Refusing it keeps random web pages from poking the pet through this port.
    if lines.any(|l| l.split_once(':').is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case("origin"))) { return Err(403); }
    let (path, query) = url.split_once('?').unwrap_or((url, ""));
    let status = path.strip_prefix('/').unwrap_or("");
    if method != "POST" || !["working", "thinking", "tool", "writing", "waiting", "done", "idle"].contains(&status) { return Err(404); }
    let agent = query.split('&').find_map(|p| p.strip_prefix("agent=")).unwrap_or("").to_lowercase();
    Ok((status.into(), agent.chars().filter(|c| c.is_ascii_alphanumeric() || "._-".contains(*c)).take(24).collect()))
}

fn answer(mut s: TcpStream, tx: &Sender<Ping>) {
    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
    let (mut got, mut buf) = (vec![], [0; 2048]);
    while got.len() < 16_384 && !got.windows(4).any(|w| w == b"\r\n\r\n") {
        match s.read(&mut buf) { Ok(n) if n > 0 => got.extend_from_slice(&buf[..n]), _ => return }
    }
    let code = match parse(&String::from_utf8_lossy(&got)) { Ok(p) => { let _ = tx.send(p); 204 } Err(code) => code };
    let _ = write!(s, "HTTP/1.1 {code} \r\nContent-Length: 0\r\nConnection: close\r\n\r\n").and_then(|_| s.flush());
}

pub fn listen(tx: Sender<Ping>) {
    // BLOOP_AGENT_PORT is for tests, next to the pet you are using
    let port = env::var("BLOOP_AGENT_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(47321);
    spawn(move || loop {
        if let Ok(l) = TcpListener::bind(("127.0.0.1", port)) { for s in l.incoming().flatten() { answer(s, &tx); } }
        sleep(Duration::from_secs(30)); // another Bloop has it; it may leave
    });
}

// ---- what the pet makes of it ----

#[derive(Debug, PartialEq)]
pub enum Does { Pose(&'static str), Needs(String), Done(String), Rest }

/// Several agents can be working at once: the pet keeps its thinking face until the last one finishes.
#[derive(Default)]
pub struct Agents { working: HashMap<String, u64>, done: HashMap<String, u64>, last: Ping, quiet_at: u64 }

impl Agents {
    pub fn busy(&self) -> bool { !self.working.is_empty() }

    /// `labels`: AGENT_LABELS in renderer.js. `now` in ms.
    pub fn hear(&mut self, (status, agent): Ping, labels: &Value, now: u64) -> Option<Does> {
        let who = if agent.is_empty() { "agent".to_string() } else { agent.clone() };
        // a hook and the watcher can both report the same finish
        if status == "done" && self.done.get(&who).is_some_and(|t| now - t < 4000) { return None; }
        let name = match labels[&agent].as_str() {
            Some(n) => n.to_string(),
            None if agent.is_empty() => "your agent".into(),
            None => agent[..1].to_uppercase() + &agent[1..], // ASCII only, see parse()
        };
        let again = self.last == (status.clone(), who.clone());
        self.last = (status.clone(), who.clone());
        self.quiet_at = now + 600_000;
        let pose = match status.as_str() { "working" | "thinking" => "think", "tool" => "read", "writing" => "knead", "waiting" => "beg", _ => "" };
        if !pose.is_empty() {
            self.working.entry(who).or_insert(now);
            return Some(if status == "waiting" && !again { Does::Needs(format!("{name} needs you.")) } else { Does::Pose(pose) });
        }
        let took = self.working.remove(&who).map_or(0, |since| now - since);
        if status == "done" {
            self.done.insert(who, now);
            return Some(Does::Done(format!("{name} is done{}.", if took > 20_000 { format!(" ({})", duration(took)) } else { String::new() })));
        }
        (!self.busy()).then_some(Does::Rest)
    }

    /// An agent that never reports back should not leave the thinking face on forever.
    pub fn gave_up(&mut self, now: u64) -> bool {
        let up = self.busy() && now >= self.quiet_at;
        if up { self.working.clear(); }
        up
    }
}

/// As fmtDuration in renderer.js.
fn duration(ms: u64) -> String {
    let s = (ms as f64 / 1000.0).round();
    let m = (s / 60.0).round();
    if s < 90.0 { format!("{s}s") } else if m < 90.0 { format!("{m} min") } else { format!("{} h", (m / 6.0).round() / 10.0) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_what_a_session_is_doing() {
        let a = |stop: Value, last: &str| classify(&json!({"type": "assistant", "message": {"stop_reason": stop, "content": [{"type": "text"}, {"type": last}]}}));
        assert_eq!(a(Value::Null, "tool_use"), Some("tool"));
        assert_eq!(a(Value::Null, "thinking"), Some("thinking"));
        assert_eq!(a(Value::Null, "text"), Some("writing"));
        assert_eq!(a(json!("tool_use"), "text"), Some("writing"));
        assert_eq!(a(json!("end_turn"), "text"), Some("done"));
        assert_eq!(classify(&json!({"type": "user", "message": {"content": "hi"}})), Some("thinking"));
        assert_eq!(classify(&json!({"type": "user", "message": {"content": [{"type": "text", "text": "[Request interrupted by user]"}]}})), Some("idle"));
        assert_eq!(classify(&json!({"type": "summary"})), None);
    }

    #[test]
    fn follows_a_turn_from_start_to_done() {
        let root = env::temp_dir().join(format!("bloop-agents-{}", std::process::id()));
        fs::create_dir_all(root.join("p")).unwrap();
        let file = root.join("p/s.jsonl");
        let add = |s: &str| { fs::OpenOptions::new().create(true).append(true).open(&file).unwrap().write_all(s.as_bytes()).unwrap(); };
        let mut w = Watch { root: root.clone(), files: HashMap::new(), scanned: None, seeded: false, shown: "idle" };
        let now = SystemTime::now;
        add("{\"type\":\"user\",\"message\":{\"content\":\"go\"}}\n");
        assert_eq!(w.tick(now()), Some("thinking"));
        assert_eq!(w.tick(now()), None);
        add("{\"type\":\"assistant\",\"message\":{\"content\":[{\"type\":\"tool_use\"}]}}\n{\"type\":\"assis"); // half a line is not looked at
        assert_eq!(w.tick(now()), Some("tool"));
        add("tant\",\"message\":{\"stop_reason\":\"end_turn\",\"content\":[{\"type\":\"text\"}]}}\n");
        assert_eq!(w.tick(now()), Some("done"));
        assert_eq!(w.tick(now()), None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn takes_pings_from_tools_but_not_from_web_pages() {
        let ask = |s: &str| parse(&format!("{s}\r\nHost: 127.0.0.1\r\n\r\n"));
        assert_eq!(ask("POST /done?agent=Cla<ude HTTP/1.1"), Ok(("done".into(), "claude".into())));
        assert_eq!(ask("POST /tool HTTP/1.1"), Ok(("tool".into(), String::new())));
        assert_eq!(ask("GET /done HTTP/1.1"), Err(404));
        assert_eq!(ask("POST /quit HTTP/1.1"), Err(404));
        assert_eq!(ask("POST /done HTTP/1.1\r\noRigin: https://example.com"), Err(403));
    }

    #[test]
    fn waits_for_the_last_agent() {
        let labels = json!({"claude": "Claude Code"});
        let mut a = Agents::default();
        let mut hear = |s: &str, who: &str, t| a.hear((s.into(), who.into()), &labels, t);
        assert_eq!(hear("thinking", "claude", 0), Some(Does::Pose("think")));
        assert_eq!(hear("waiting", "zed", 10), Some(Does::Needs("Zed needs you.".into())));
        assert_eq!(hear("waiting", "zed", 20), Some(Does::Pose("beg")));
        assert_eq!(hear("idle", "zed", 30), None, "claude is still at it");
        assert_eq!(hear("done", "claude", 125_000), Some(Does::Done("Claude Code is done (2 min).".into())));
        assert_eq!(hear("done", "claude", 126_000), None, "told twice");
        assert_eq!(hear("idle", "", 130_000), Some(Does::Rest));
        assert!(!a.busy());
    }
}
