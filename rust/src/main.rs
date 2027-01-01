#![windows_subsystem = "windows"]
//! Bloop's pet without a browser: a see-through window that plays the pictures made by rust/bake.
//! It talks in bubbles, reminds you to stretch and drink, and climbs onto windows.
//! A click opens the chat above it (chat.rs); its logic is today's app, started without a browser and gone again when idle.
mod agents;
mod audio;
mod brain;
mod canvas;
mod care;
mod chat;
mod eyes;
mod frames;
mod gdip;
mod hands;
mod http;
mod ink;
mod js;
mod media;
mod music;
mod panel;
mod perches;
mod pointer;
mod rows;
mod sys;
mod talk;
mod uia;

use agents::{Agents, Does, Follow, Ping};
use brain::{Brain, Settings};
use canvas::Canvas;
use care::Care;
use frames::Frames;
use media::Cmd;
use panel::{Panel, Part};
use perches::Ledge;
use serde_json::{json, Value};
use std::{
    env, fs,
    io::{BufRead, BufReader, ErrorKind},
    mem::zeroed,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    rc::Rc,
    process::{Child, Command, Stdio},
    ptr::{null, null_mut},
    sync::{atomic::{AtomicPtr, Ordering::Relaxed}, mpsc::{channel, Receiver, Sender}},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::{Dwm::DwmFlush, Gdi::*},
    Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT},
    System::{LibraryLoader::GetModuleHandleW, SystemInformation::{GetLocalTime, GetTickCount}, Threading::{CreateMutexW, CREATE_NO_WINDOW}},
    UI::{HiDpi::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
};

/// Space under the pet, as in the Electron window (CSS pixels).
const GAP: f64 = 6.0;
const WM_MOUSELEAVE: u32 = 0x02A3; // windows-sys keeps it in a much bigger feature
const WM_TRAY: u32 = WM_APP + 1;
const WM_CALL: u32 = WM_APP + 3;
const QUICK: &str = "pet-frames.new.quick";
const MENU_CHAT: usize = 1;
const MENU_NAP: usize = 2;
const MENU_QUIT: usize = 3;
const MENU_STOP: usize = 4;
const MENU_FEED: usize = 5;
const MENU_PLAY: usize = 6;
const MENU_PEEK: usize = 7;

struct Hop { since: u64, from: (f64, f64), to: (f64, f64), bend: f64, ledge: Option<Ledge> }

struct Press { start: POINT, last: POINT, origin: (f64, f64), moved: bool, turns: Vec<u64>, sign: i32, shook: bool }

/// Something being said with the Copilot key held, and when it was let go.
struct Said { mic: audio::Recording, until: Option<u64> }

/// Today's app while it has the screen (or is on its way).
/// `ui`: our own chat window shows it (chat.rs) and the pet stays; without it, today's window takes the pet's place.
struct Guest { child: Child, lines: Receiver<String>, on_screen: bool, voice: Option<talk::Line>, ui: Option<Rc<talk::Line>>, ready: bool, leaving: bool }

struct Pet {
    win: HWND,
    started: Instant,
    dpi: f64,
    data: PathBuf,
    app: Option<App>,
    own_data: bool,
    state: Value,
    set: Settings,
    frames: Option<Frames>,
    canvas: Option<Canvas>,
    shown: Option<(usize, bool)>,
    brain: Brain,
    /// Where the pet's feet are: middle and bottom of its box, in screen pixels.
    x: f64,
    y: f64,
    fall: Option<f64>,
    hop: Option<Hop>,
    /// Edges found on the screen to stand on, and the one underfoot (None: the bottom of the screen).
    ledges: Vec<Ledge>,
    perch: Option<Ledge>,
    last_scan: u64,
    bubble: HWND,
    words: Option<Canvas>,
    words_until: u64,
    talk_until: u64,
    /// The pinned note, and whether it is what the bubble's window shows.
    pin: Option<(String, Canvas)>,
    pinned: bool,
    /// Something to say a moment into a state: (when, the state's start or None for any, text, how long)
    later: Option<(u64, Option<u64>, String, u64)>,
    quipped: u64,
    next_stretch: u64,
    next_water: u64,
    next_remark: u64,
    /// Lines the AI made up earlier, and when to ask it for more.
    remarks: Vec<String>,
    next_ask: u64,
    care: Care,
    /// The care numbers in state.json are older than ours; when they were last written.
    care_dirty: bool,
    care_saved: u64,
    last_hungry: u64,
    /// Purrs in a row, and the last one.
    purrs: (u32, u64),
    pings: (Sender<Ping>, Receiver<Ping>),
    agents: Agents,
    follow: Option<Follow>,
    last_ping: Option<Value>,
    typing: Option<talk::Key>,
    /// How many keys were pressed when, over the last two seconds.
    keys: Vec<(u64, u32)>,
    /// Peek mode: at the screen edge now, and until when it steps out.
    tucked: bool,
    out_until: u64,
    press: Option<Press>,
    stretch: (usize, u64),
    eyes: usize,
    cursor: Option<(POINT, u64)>,
    last_look: u64,
    last_step: u64,
    last_top: u64,
    last_due: u64,
    last_hunt: u64,
    last_greet: u64,
    hover: Option<POINT>,
    petted: (f64, u64),
    asleep_alone: bool,
    away_since: u64,
    guest: Option<Guest>,
    key: Option<talk::Key>,
    said: Option<Said>,
    ear: music::Listening,
    remote: media::Remote,
    dancing: bool,
    beats: u32,
    /// The last beat: when, how high it bounces, and to which side.
    beat: (u64, f64, bool),
    last_music: u64,
    panel_win: HWND,
    panel: Option<Panel>,
    /// What the panel shows until the player has caught up with a button or slider.
    pretend: Option<(media::Song, u64)>,
    sliding: Option<Part>,
    baker: Option<Child>,
    /// The standing pose of the new look is up already, while the rest is being drawn.
    quick: bool,
    bake_failed: bool,
    chatting: bool,
    /// What the page wants the pet to do while it chats, and whether Bloop is using the computer.
    pose: String,
    working: bool,
    /// A question from the app is open, which must not end up underneath.
    dialog: bool,
    /// The countdown is what the bubble shows.
    counting: bool,
    /// What to start when the app has left.
    after: Option<&'static str>,
    sound: Vec<u8>,
    timer: u32,
}

fn read_json(path: &Path) -> Value { fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null) }
fn unix_ms() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64) }
fn cursor_pos() -> POINT { let mut p = POINT { x: 0, y: 0 }; unsafe { GetCursorPos(&mut p); } p }
fn far(a: POINT, b: POINT) -> f64 { f64::hypot((a.x - b.x) as f64, (a.y - b.y) as f64) }

/// Today's app: its program, and the folder to run with it when that is plain Electron.
struct App { exe: PathBuf, folder: Option<PathBuf> }
impl App {
    fn start(&self) -> Command {
        let mut c = quietly(Command::new(&self.exe));
        c.args(&self.folder);
        c
    }
}
fn quietly(mut c: Command) -> Command { c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(CREATE_NO_WINDOW); c }
/// BLOOP_APP, the installed app this program came with (we are in its resources folder), or the checkout it was built in.
fn find_app() -> Option<App> {
    let electron = "node_modules/electron/dist/electron.exe";
    let has = |d: &Path| d.join("rust/bake/main.js").is_file() && d.join(electron).is_file();
    let exe = env::current_exe().ok()?;
    if env::var_os("BLOOP_APP").is_none() && exe.with_file_name("app.asar").is_file() {
        let exe = exe.parent()?.with_file_name("Bloop.exe");
        if exe.is_file() { return Some(App { exe, folder: None }); }
    }
    env::var_os("BLOOP_APP").map(PathBuf::from).into_iter().chain(exe.ancestors().map(Path::to_path_buf)).find(|d| has(d)).map(|d| App { exe: d.join(electron), folder: Some(d) })
}

impl Pet {
    fn now(&self) -> u64 { self.started.elapsed().as_millis() as u64 }

    fn read_state(&mut self) {
        let path = self.data.join("state.json");
        let mut state = read_json(&path);
        if state.is_null() { state = read_json(&self.data.join("state.json.bak")); }
        let was = (self.set.stretch_min, self.set.water_min);
        self.set = Settings::read(&state);
        self.state = state;
        if was != (self.set.stretch_min, self.set.water_min) || self.next_remark == 0 {
            let now = self.now();
            let after = |min: f64| if min > 0.0 { now + (min * 60_000.0) as u64 } else { u64::MAX };
            (self.next_stretch, self.next_water) = (after(self.set.stretch_min), after(self.set.water_min));
            self.next_remark = now + 150_000;
        }
        if self.set.talk != self.key.is_some() { self.key = if self.set.talk { talk::Key::copilot() } else { None }; }
        if self.set.typing != self.typing.is_some() { self.typing = if self.set.typing { talk::Key::typing() } else { None }; }
        if self.set.agents != self.follow.is_some() { self.follow = self.set.agents.then(|| Follow::start(self.pings.0.clone())); }
        self.care = Care::read(&self.state["care"], unix_ms());
        self.care_dirty = false;
        if !self.set.roam { self.ledges.clear(); if self.perch.take().is_some() { self.fall = Some(0.0); } }
    }

    /// Changes state.json, which belongs to today's app whenever that runs: `edit` gets the file as it is now.
    fn save_state(&mut self, edit: impl Fn(&mut Value)) {
        edit(&mut self.state);
        if self.guest.is_some() { return; }
        let path = self.data.join("state.json");
        let mut now = match fs::read(&path) {
            Ok(b) => match serde_json::from_slice::<Value>(&b) { Ok(v) if v.is_object() => v, _ => return }, // damaged: the app has its own way back from that
            Err(e) if e.kind() == ErrorKind::NotFound && !self.data.join("state.json.bak").exists() => json!({}),
            Err(_) => return,
        };
        edit(&mut now);
        let tmp = self.data.join("state.json.tmp");
        if let Ok(text) = serde_json::to_vec_pretty(&now) { if fs::write(&tmp, text).is_ok() { let _ = fs::rename(&tmp, &path); } }
    }
    fn save_care(&mut self) {
        if !self.care_dirty { return; }
        let care = self.care.write();
        self.save_state(|s| s["care"] = care.clone());
        self.care_dirty = false;
        self.care_saved = self.now();
    }

    /// What the pictures must have been made for. Matches `key` in rust/bake/main.js.
    fn wanted(&self) -> Value {
        // nothing chosen yet: whatever the pictures have is the default look
        let look = if self.state["look"].is_null() { self.frames.as_ref().map_or(Value::Null, |f| f.key["look"].clone()) } else { self.state["look"].clone() };
        let some = |k: &str| match &self.state[k] { Value::String(s) if s.is_empty() => Value::Null, v => v.clone() };
        json!({ "v": 4, "look": look, "theme": self.state["theme"].as_str().unwrap_or("classic"), "accent": some("accent"), "scale": self.scale(), "dpi": self.dpi })
    }

    fn scale(&self) -> f64 { self.state["settings"]["scale"].as_f64().filter(|s| *s != 0.0).unwrap_or(1.0).clamp(0.5, 2.0) }

    fn load_frames(&mut self, file: &str) {
        let path = self.data.join(file);
        if let Ok(f) = Frames::open(&path) {
            self.brain.set_extras(&f.extras);
            self.canvas = Canvas::new(f.w, f.h);
            self.frames = Some(f);
            self.shown = None;
            self.pin = None; // the colours may be new
        }
    }

    /// Draws the pictures again when the look, size, theme or screen scaling changed. The old ones stay up meanwhile.
    fn refresh_frames(&mut self) {
        let fits = self.frames.as_ref().is_some_and(|f| same(&f.key, &self.wanted()));
        if fits || self.baker.is_some() || self.bake_failed { return; }
        let Some(app) = &self.app else { return };
        let _ = fs::remove_file(self.data.join(QUICK));
        self.quick = false;
        self.baker = app.start().arg("--bake")
            .arg(format!("--state={}", self.data.join("state.json").display()))
            .arg(format!("--out={}", self.data.join("pet-frames.new").display()))
            .arg(format!("--dpi={}", self.dpi))
            .spawn().ok();
        self.bake_failed = self.baker.is_none();
    }

    fn check_baker(&mut self) {
        let Some(b) = &mut self.baker else { return };
        let Ok(Some(status)) = b.try_wait() else {
            if !self.quick && self.data.join(QUICK).is_file() { self.quick = true; self.load_frames(QUICK); }
            return;
        };
        self.baker = None;
        self.frames = None; // closes the old file, or Windows would not let it be replaced
        let swapped = status.success() && fs::rename(self.data.join("pet-frames.new"), self.data.join("pet-frames.bin")).is_ok();
        self.load_frames("pet-frames.bin");
        let _ = fs::remove_file(self.data.join(QUICK));
        self.bake_failed = !swapped;
        self.refresh_frames(); // the look may have changed again meanwhile
        if self.frames.is_none() && self.baker.is_none() {
            // without pictures there is no pet: let today's app be the whole of it
            if self.app.as_ref().is_none_or(|a| a.start().arg("--classic").spawn().is_err()) {
                let text = wide("Bloop could not draw its pictures. Please install it again.");
                unsafe { MessageBoxW(null_mut(), text.as_ptr(), wide("Bloop").as_ptr(), MB_ICONERROR); }
            }
            unsafe { PostQuitMessage(1); }
        }
    }

    fn work_area(&self) -> RECT {
        unsafe {
            let mon = MonitorFromPoint(POINT { x: self.x as i32, y: self.y as i32 - 1 }, MONITOR_DEFAULTTONEAREST);
            let mut info: MONITORINFO = zeroed();
            info.cbSize = size_of::<MONITORINFO>() as u32;
            GetMonitorInfoW(mon, &mut info);
            info.rcWork
        }
    }
    /// Where the feet go to stand on something at height `y`.
    fn on(&self, y: f64) -> f64 { y - GAP * self.dpi }
    fn floor(&self) -> f64 { self.on(self.work_area().bottom as f64) }
    fn size(&self) -> (f64, f64) { self.frames.as_ref().map_or((130.0, 145.0), |f| (f.pet[2] as f64, f.pet[3] as f64)) }

    /// Moves sideways, staying on the screen. True when it reached an edge.
    fn walk(&mut self, dx: f64) -> bool {
        let wa = self.work_area();
        let half = self.size().0 / 2.0;
        let (min, max) = (wa.left as f64 + half, wa.right as f64 - half);
        let x = self.x + dx;
        self.x = x.clamp(min, max.max(min));
        self.y = self.perch.map_or_else(|| self.floor(), |l| self.on(l.y));
        if self.perch.is_some_and(|l| self.x < l.x1 || self.x > l.x2) { self.drop_down(); } // walked off the end
        x <= min || x >= max
    }

    fn enter(&mut self, state: &str, ms: u64) { let now = self.now(); self.brain.enter(state, now, ms); }

    fn drop_down(&mut self) { self.perch = None; self.hop = None; self.fall = Some(0.0); }

    // ---- roaming ----

    /// Looks for edges in the part of the screen Bloop may climb. Bloop is left out of the picture, so the ledge under it still shows.
    fn scan(&mut self) {
        self.last_scan = self.now();
        let wa = self.work_area();
        let height = (wa.bottom - wa.top) as f64;
        // not too high, with room for the pet above
        let top = (wa.top as f64 + 150.0 * self.scale() * self.dpi).max(wa.bottom as f64 - height * self.set.roam_high).floor() as i32;
        let (full_w, full_h) = (wa.right - wa.left, wa.bottom - top);
        let shrink = 2.0 * self.dpi;
        let (w, h) = ((full_w as f64 / shrink) as i32, (full_h as f64 / shrink) as i32);
        if w < 20 || h < 2 { return; }
        let Some(mut shot) = Canvas::new(w, h) else { return };
        let got = unsafe {
            for win in [self.win, self.bubble, self.panel_win] { SetWindowDisplayAffinity(win, WDA_EXCLUDEFROMCAPTURE); }
            DwmFlush();
            let screen = GetDC(null_mut());
            SetStretchBltMode(shot.dc, HALFTONE);
            let ok = StretchBlt(shot.dc, 0, 0, w, h, screen, wa.left, top, full_w, full_h, SRCCOPY);
            ReleaseDC(null_mut(), screen);
            for win in [self.win, self.bubble, self.panel_win] { SetWindowDisplayAffinity(win, WDA_NONE); }
            ok != 0
        };
        if !got { return; } // no screen access right now; try again next time
        let (kx, ky) = (full_w as f64 / w as f64, full_h as f64 / h as f64);
        let lowest = wa.bottom as f64 - 10.0 * self.dpi; // not the bottom itself
        self.ledges = perches::find_ledges(shot.pixels(), w as usize, self.set.roam_text).into_iter()
            .map(|l| Ledge { x1: wa.left as f64 + l.x1 * kx, x2: wa.left as f64 + (l.x2 + 1.0) * kx, y: top as f64 + l.y * ky })
            .filter(|l| l.y < lowest).collect();
        // the ledge underfoot is gone (the window moved, closed or scrolled): fall
        if let Some(p) = self.perch {
            if !self.ledges.iter().any(|l| (l.y - p.y).abs() <= 2.0 * ky && l.x1 < p.x2 && l.x2 > p.x1) { self.drop_down(); }
        }
    }

    /// Jumps to a ledge in reach, or back down.
    fn try_hop(&mut self) {
        if !self.set.roam || self.fall.is_some() || self.hop.is_some() || self.guest.is_some() { return; }
        self.scan();
        if self.fall.is_some() { return; }
        let wa = self.work_area();
        let bottom = Ledge { x1: wa.left as f64, x2: wa.right as f64, y: wa.bottom as f64 };
        let mut all = self.ledges.clone();
        if self.perch.is_some() { all.push(bottom); }
        let k = self.scale() * self.dpi;
        let reach = perches::Reach { side: 360.0 * k, up: 300.0 * k, down: 420.0 * k };
        let (w, brain) = (self.size().0, &mut self.brain);
        let Some((to, x)) = perches::pick_hop(&all, self.x, self.y + GAP * self.dpi, reach, w, || brain.random()) else { return };
        let x = x.clamp(wa.left as f64 + w / 2.0, wa.right as f64 - w / 2.0);
        let y = self.on(to.y);
        let bend = 2.0 * (self.y.min(y) - 70.0 * k) - (self.y + y) / 2.0; // the arc peaks 70 px above the higher end
        self.brain.dir = if x >= self.x { 1 } else { -1 };
        self.hop = Some(Hop { since: self.now(), from: (self.x, self.y), to: (x, y), bend, ledge: (to != bottom).then_some(to) });
        self.perch = None;
    }

    // ---- talking ----

    fn say(&mut self, text: &str, ms: u64) {
        if self.chatting { return; } // the chat is where the bubble would be
        let Some(f) = &self.frames else { return };
        let mut chars = text.chars();
        let text: String = chars.next().into_iter().flat_map(char::to_uppercase).chain(chars).collect();
        self.words = canvas::bubble(&text, self.dpi, &f.colors);
        self.counting = false;
        let now = self.now();
        self.words_until = now + ms;
        self.talk_until = now + ms.min(2200);
        self.place_words(true);
    }

    /// Says it in the chat when that is open.
    fn tell(&mut self, text: &str, ms: u64) {
        if self.chatting { self.tell_page(json!({ "e": "tell", "v": text })); } else { self.say(text, ms); }
    }
    fn tell_page(&self, what: Value) { if let Some(ui) = self.guest.as_ref().and_then(|g| g.ui.as_ref()) { ui.send(&what.to_string(), &[]); } }

    /// Something you should not miss: a jump, a chirp, a bubble and a notification.
    fn announce(&mut self, text: &str) {
        self.peek_out(9500);
        self.enter("jump", 1800);
        self.chirp();
        self.tell(text, 9000);
        self.notify(text);
    }

    /// The look's own voice.
    fn chirp(&mut self) {
        let Some(f) = self.frames.as_ref().filter(|f| f.chirp.len() > 44 && self.set.volume > 0.0) else { return };
        let mut wav = f.chirp.clone();
        for s in wav[44..].chunks_exact_mut(2) { s.copy_from_slice(&((i16::from_le_bytes([s[0], s[1]]) as f64 * self.set.volume) as i16).to_le_bytes()); }
        self.play(wav);
    }
    fn play(&mut self, wav: Vec<u8>) {
        unsafe {
            PlaySoundW(null(), null_mut(), 0); // it plays from our memory
            self.sound = wav;
            if !self.sound.is_empty() { PlaySoundW(self.sound.as_ptr().cast(), null_mut(), SND_MEMORY | SND_ASYNC | SND_NODEFAULT); }
        }
    }

    /// The pinned note sits where the bubble goes, while nothing is being said.
    fn show_pin(&mut self) {
        let text = self.state["pin"].as_str().unwrap_or("").to_string();
        if self.words.is_some() || self.chatting || text.is_empty() {
            if std::mem::take(&mut self.pinned) && self.words.is_none() { unsafe { ShowWindow(self.bubble, SW_HIDE); } }
            return;
        }
        let Some(f) = &self.frames else { return };
        if self.pin.as_ref().is_none_or(|p| p.0 != text) { self.pinned = false; self.pin = canvas::pin(&text, self.dpi, &f.colors).map(|c| (text, c)); }
        let Some((_, c)) = &self.pin else { return };
        let to = self.above(c);
        unsafe {
            if self.pinned && IsWindowVisible(self.bubble) != 0 { SetWindowPos(self.bubble, null_mut(), to.x, to.y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE); }
            else if c.show(self.bubble, to, 1.0) { ShowWindow(self.bubble, SW_SHOWNOACTIVATE); self.pinned = true; }
        }
    }

    /// Where something goes that hangs above the pet, kept on the screen.
    fn above(&self, c: &Canvas) -> POINT {
        let wa = self.work_area();
        POINT {
            x: (self.x as i32 - c.w / 2).min(wa.right - c.w).max(wa.left),
            y: ((self.y - self.size().1 - 39.0 * self.dpi) as i32 - c.h).max(wa.top),
        }
    }

    /// Keeps the bubble above the pet and on the screen. Clicking it hides it.
    fn place_words(&mut self, fresh: bool) {
        let Some(c) = &self.words else { return };
        let to = self.above(c);
        unsafe {
            if fresh {
                if c.show(self.bubble, to, 1.0) { ShowWindow(self.bubble, SW_SHOWNOACTIVATE); }
            } else if IsWindowVisible(self.bubble) == 0 {
                self.words = None;
            } else {
                SetWindowPos(self.bubble, null_mut(), to.x, to.y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
            }
        }
    }

    fn hush(&mut self) { self.words = None; self.later = None; self.talk_until = 0; unsafe { ShowWindow(self.bubble, SW_HIDE); } }

    /// "Sam, ", or nothing when Bloop doesn't know your name.
    fn name(&self) -> String { self.state["name"].as_str().filter(|n| !n.is_empty()).map_or(String::new(), |n| format!("{n}, ")) }

    fn chat_a_little(&mut self, now: u64) {
        if self.words.is_some() { if now >= self.words_until { self.hush(); } else { self.place_words(false); } }
        if self.guest.is_some() || self.press.is_some() { return; }
        // a few states say something short when they start (sometimes)
        if self.quipped != self.brain.since {
            self.quipped = self.brain.since;
            let quip = self.frames.as_ref().and_then(|f| f.quips.get(&self.brain.state)).cloned();
            if let Some((text, delay)) = quip {
                if self.brain.random() <= 0.55 { self.later = Some((now + delay, Some(self.brain.since), text, 1800)); }
            }
        }
        if self.later.as_ref().is_some_and(|l| now >= l.0) {
            if let Some((_, since, text, ms)) = self.later.take() {
                if since.is_none_or(|s| s == self.brain.since) { self.say(&text, ms); }
            }
        }
        if now >= self.next_stretch {
            self.next_stretch = now + (self.set.stretch_min * 60_000.0) as u64;
            self.peek_out(8500);
            self.enter("stretch", 3400);
            self.quipped = self.brain.since;
            self.say(&format!("{}stretch with me. Arms up, shoulders back.", self.name()), 8000);
            self.notify("Stretch break");
        }
        if now >= self.next_water {
            self.next_water = now + (self.set.water_min * 60_000.0) as u64;
            self.peek_out(8500);
            self.chirp();
            self.say(&format!("{}drink some water.", self.name()), 8000);
            self.notify("Drink some water");
        }
        if now >= self.next_remark {
            self.next_remark = now + 150_000 + (self.brain.random() * 210_000.0) as u64;
            if self.words.is_some() || !self.brain.calm() { return; }
            // the AI makes up several at once, so today's app has to start only now and then for this
            if self.set.ai_remarks && self.remarks.is_empty() && now >= self.next_ask {
                self.next_ask = now + 6 * 3_600_000; // sooner when it does answer
                return self.call_app("remarks");
            }
            let n = self.frames.as_ref().map_or(0, |f| f.lines.len());
            let i = (self.brain.random() * n as f64) as usize;
            let Some(line) = self.remarks.pop().filter(|_| self.set.ai_remarks).or_else(|| self.frames.as_ref()?.lines.get(i).cloned()) else { return };
            self.say(&line, (line.chars().count() as u64 * 70).max(4000));
        }
    }

    // ---- hunger, mood and bond ----

    /// A minute at a time. Today's app does this itself while it runs.
    fn grow_hungry(&mut self, now: u64) {
        self.brain.hunger = if self.set.care { self.care.hunger } else { 0.0 };
        if self.guest.is_some() || !self.care.pass(unix_ms()) { return; }
        self.care_dirty = true;
        if now - self.care_saved > 600_000 { self.save_care(); }
        if self.set.care && self.care.hunger >= 80.0 && (self.last_hungry == 0 || now - self.last_hungry > 900_000) && self.press.is_none() && self.brain.calm() {
            self.last_hungry = now;
            self.enter("sad", 4500);
            self.say(&format!("{}my tummy is rumbling. Right-click, then Feed me. Or type /feed.", self.name()), 7000);
        }
    }

    fn feed(&mut self) {
        if !self.care.feed() { self.enter("hiccup", 2600); self.quipped = self.brain.since; self.say("I'm stuffed. Maybe later.", 3000); return; }
        self.enter("eat", 3200);
        self.chirp();
        let i = self.brain.random();
        let line = self.frames.as_ref().and_then(|f| { let l = f.words["fed"].as_array()?; l.get((i * l.len() as f64) as usize)?.as_str().map(String::from) });
        self.later = line.map(|l| (self.now() + 3300, None, l, 3000));
        self.bond(2.0);
    }

    fn play_ball(&mut self) {
        self.enter("play", 4800);
        self.chirp();
        self.care.fond(4.0);
        self.bond(1.0);
    }

    /// It purred: four times in a short while, and it loves you too.
    fn petted(&mut self, now: u64) {
        self.purrs = (if self.purrs.1 > 0 && now - self.purrs.1 < 40_000 { self.purrs.0 + 1 } else { 1 }, now);
        if self.guest.is_some() { return; }
        self.care.fond(3.0);
        self.bond(0.2);
        if self.purrs.0 >= 4 {
            self.purrs.0 = 0;
            self.enter("love", 3200);
            self.say(&format!("{}I love you too.", self.name()), 3500);
        }
    }

    fn bond(&mut self, by: f64) {
        let level = self.frames.as_ref().and_then(|f| self.care.closer(by, &f.words["levels"]));
        self.care_dirty = true;
        self.save_care();
        if let Some(l) = level {
            let what = if l == "Acquaintance" { "acquaintances".into() } else { l.to_lowercase() + "s" };
            self.later = Some((self.now() + 1800, None, format!("{}we're officially {what} now.", self.name()), 5000));
        }
    }

    /// Something from the menu that today's app does itself while it runs, because the numbers are then its own.
    fn menu_action(&mut self, what: &str, pose: &str, here: fn(&mut Self)) {
        if self.guest.is_some() { self.enter(pose, 3200); self.tell_page(json!({ "e": "menu", "v": what })); } else { here(self); }
    }

    // ---- reacting to typing, and to coding agents ----

    fn feel_typing(&mut self, now: u64) {
        let (keys, wheel) = (talk::KEYS.swap(0, Relaxed), talk::WHEEL.swap(0, Relaxed));
        if keys + wheel == 0 { return; }
        let state = self.brain.state.as_str();
        if ["think", "drag", "stretch", "overheat"].contains(&state) { return; }
        if keys > 0 {
            self.keys.push((now, keys));
            self.keys.retain(|k| now - k.0 < 2000);
            if self.keys.iter().map(|k| k.1).sum::<u32>() >= 20 {
                self.keys.clear();
                self.enter("overheat", 5000);
                self.say("Too fast. Too fast.", 3000);
            } else { self.keep_at("knead", 700, now); }
        } else if !self.chatting { self.keep_at("paper", 1400, now); }
    }
    fn keep_at(&mut self, state: &str, ms: u64, now: u64) {
        if self.brain.state == state { self.brain.until = self.brain.until.max(now + ms); } else { self.enter(state, ms); }
    }

    fn hear_agents(&mut self, now: u64) {
        while let Ok(ping) = self.pings.1.try_recv() {
            self.last_ping = Some(json!({ "e": "ping", "status": ping.0, "agent": if ping.1.is_empty() { "agent" } else { &ping.1 }, "at": unix_ms() }));
            if let Some(p) = &self.last_ping { self.tell_page(p.clone()); } // for /agent
            let does = self.agents.hear(ping, self.frames.as_ref().map_or(&Value::Null, |f| &f.words["agents"]), now);
            let free = self.press.is_none();
            match does {
                Some(Does::Pose(p)) if free => self.enter(p, 600_000),
                Some(Does::Needs(t)) => {
                    if free { self.enter("beg", 600_000); self.quipped = self.brain.since; }
                    let t = self.name() + &t;
                    self.peek_out(8000);
                    self.chirp();
                    self.tell(&t, 8000);
                    self.notify(&t);
                }
                Some(Does::Done(t)) => { let t = self.name() + &t; self.announce(&t); }
                Some(Does::Rest) => self.agents_rest(),
                _ => {}
            }
        }
        if self.agents.gave_up(now) { self.agents_rest(); }
    }
    fn agents_rest(&mut self) { if !self.working && ["think", "read", "knead", "beg"].contains(&self.brain.state.as_str()) { self.enter("idle", 500); } }

    // ---- peek mode: half behind the edge of the screen ----

    fn peek_out(&mut self, ms: u64) { if self.set.peek { self.out_until = self.now() + ms; } }

    fn set_peek(&mut self, on: bool) {
        if self.guest.is_some() { self.tell_page(json!({ "e": "peek", "v": on })); } else { self.save_state(|s| s["settings"]["peek"] = on.into()); }
        self.set = Settings::read(&self.state);
        self.set.peek = on; // the app may not have saved it yet
        if on { self.out_until = 0; self.enter("idle", 2000); }
    }

    fn tuck_in(&mut self, now: u64) {
        if !self.set.peek || self.chatting || self.press.as_ref().is_some_and(|p| p.moved) {
            if std::mem::take(&mut self.tucked) && self.press.is_none() { self.walk_in(); }
            return;
        }
        self.tucked = true;
        (self.perch, self.hop, self.fall) = (None, None, None);
        if ["walk", "zoomies", "chase"].contains(&self.brain.state.as_str()) { self.enter("idle", 2000); }
        let wa = self.work_area();
        let out = if now < self.out_until { 220.0 * self.dpi } else { 0.0 };
        self.x = if self.set.peek_left { wa.left as f64 + out } else { wa.right as f64 - 1.0 - out };
        self.y = self.floor();
    }

    // ---- tray icon and notifications ----

    fn tray(&self, action: NOTIFY_ICON_MESSAGE, note: &str) {
        // shortcut: if Explorer restarts, the icon stays away until Bloop does too
        unsafe {
            let mut d: NOTIFYICONDATAW = zeroed();
            d.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
            d.hWnd = self.win;
            d.uID = 1;
            d.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
            d.uCallbackMessage = WM_TRAY;
            let png = include_bytes!("../../assets/tray.png");
            d.hIcon = CreateIconFromResourceEx(png.as_ptr(), png.len() as u32, 1, 0x0003_0000, 0, 0, 0);
            let put = |to: &mut [u16], text: &str| to.iter_mut().zip(wide(text)).for_each(|(a, b)| *a = b);
            put(&mut d.szTip, "Bloop");
            if !note.is_empty() {
                d.uFlags |= NIF_INFO;
                put(&mut d.szInfoTitle, "Bloop");
                put(&mut d.szInfo, note);
            }
            Shell_NotifyIconW(action, &d);
            DestroyIcon(d.hIcon);
        }
    }
    fn notify(&self, text: &str) { self.tray(NIM_MODIFY, text); }

    // ---- talking to Bloop ----

    /// Records while the Copilot key is held and hands it to today's app, which opens meanwhile.
    fn hear_talk(&mut self, now: u64) {
        let held = self.key.is_some() && talk::HELD.load(Relaxed);
        match &mut self.said {
            None if held => {
                self.said = Some(Said { mic: audio::Recording::start(), until: None });
                self.tell_app("down", &[]);
            }
            Some(s) if s.until.is_none() && !held => s.until = Some(now + 200), // the last word is often still being spoken
            Some(s) if s.until.is_some_and(|t| now >= t) => {
                let Some(s) = self.said.take() else { return };
                match s.mic.finish() {
                    Ok(heard) => {
                        let bytes: Vec<u8> = heard.iter().flat_map(|v| v.to_le_bytes()).collect();
                        self.tell_app(&format!("audio {}", bytes.len()), &bytes);
                    }
                    Err(why) => self.tell_app(&format!("note No microphone: {}", why.replace(['\r', '\n'], " ")), &[]),
                }
            }
            _ => {}
        }
    }

    fn tell_app(&mut self, head: &str, body: &[u8]) {
        self.call_app("chat"); // does nothing when it is already there
        if let Some(v) = self.guest.as_ref().and_then(|g| g.voice.as_ref()) { v.send(head, body); }
    }

    // ---- music ----

    fn dance(&mut self, now: u64) {
        let heard = self.ear.heard();
        if heard.playing != self.dancing {
            self.dancing = heard.playing;
            if self.dancing {
                if self.guest.is_none() && self.press.is_none() { self.enter("groove", 5000); }
                if self.last_music == 0 || now - self.last_music > 90_000 {
                    let line = ["Oh, music. Nice.", "Okay, I can hear that.", "Now we are talking.", "Good one."][(self.brain.random() * 4.0) as usize];
                    self.say(line, 3500);
                }
                self.last_music = now;
            } else if self.brain.state == "groove" { self.enter("idle", 500); }
        }
        if heard.beats != self.beats {
            self.beats = heard.beats;
            self.beat = (now, 2.0 * (1.0 + (heard.level as f64 * 2.5).min(2.0)), !self.beat.2);
        }
        if !self.dancing || self.guest.is_some() || self.set.peek { if self.panel.is_some() { self.hide_panel(); } return; }

        let k = self.dpi * self.set.panel_size;
        let new = self.panel.as_ref().is_none_or(|p| !p.fits(self.set.panel, k));
        if new {
            self.panel = Panel::new(self.set.panel, k);
            self.remote.send(Cmd::Watch(self.set.panel != panel::Shown::default()));
        }
        if self.pretend.as_ref().is_some_and(|p| now >= p.1) && self.sliding.is_none() { self.pretend = None; }
        let song = self.pretend.as_ref().map_or_else(|| self.remote.song(), |p| p.0.clone());
        let (wa, size) = (self.work_area(), self.size());
        let (Some(p), Some(f)) = (&mut self.panel, &self.frames) else { return };
        // on the side with more room, clear of the pet
        let gap = size.0 / 2.0 + 24.0 * self.dpi;
        let x = if self.x > (wa.left + wa.right) as f64 / 2.0 { self.x - gap - p.canvas.w as f64 } else { self.x + gap };
        let y = self.y + (GAP - 40.0 * self.state["settings"]["scale"].as_f64().unwrap_or(1.0)) * self.dpi - p.canvas.h as f64;
        let to = POINT { x: (x as i32).min(wa.right - p.canvas.w).max(wa.left), y: (y as i32).max(wa.top) };
        if p.draw(&song, &heard, &f.colors) || new {
            if p.canvas.show(self.panel_win, to, 1.0) && new { unsafe { ShowWindow(self.panel_win, SW_SHOWNOACTIVATE); } }
        } else {
            unsafe { SetWindowPos(self.panel_win, null_mut(), to.x, to.y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE); }
        }
    }

    fn hide_panel(&mut self) {
        self.panel = None;
        self.pretend = None;
        self.sliding = None;
        self.remote.send(Cmd::Watch(false));
        unsafe { ShowWindow(self.panel_win, SW_HIDE); }
    }

    /// Mouse on the panel. `x`, `y`: inside it.
    fn use_panel(&mut self, msg: u32, x: i32, y: i32) {
        let Some(p) = &self.panel else { return };
        let until = self.now() + 1500;
        let mut song = self.pretend.take().map_or_else(|| self.remote.song(), |p| p.0);
        match msg {
            WM_LBUTTONDOWN => match p.part_at(x, y) {
                Some(Part::Play) => { song.toggle(); self.remote.send(Cmd::Toggle); }
                Some(Part::Prev) => self.remote.send(Cmd::Prev),
                Some(Part::Next) => self.remote.send(Cmd::Next),
                Some(slider) => { self.sliding = Some(slider); unsafe { SetCapture(self.panel_win); } }
                None => {}
            },
            WM_LBUTTONUP => {
                if self.sliding == Some(Part::Seek) && song.dur > 0.0 { self.remote.send(Cmd::Seek(p.along(Part::Seek, x) * song.dur)); }
                if self.sliding.take().is_some() { unsafe { ReleaseCapture(); } }
            }
            _ => {}
        }
        match self.sliding {
            Some(Part::Seek) if song.dur > 0.0 => song.move_to(p.along(Part::Seek, x) * song.dur),
            Some(Part::Volume) => { song.vol = p.along(Part::Volume, x) as f32; self.remote.send(Cmd::Volume(song.vol)); }
            _ => {}
        }
        self.pretend = Some((song, until));
    }

    // ---- today's app ----

    /// A click on the pet, the tray icon or the shortcut: opens the chat, or closes it.
    fn toggle_chat(&mut self) {
        match &self.guest {
            Some(g) if g.leaving => self.after = Some("chat"),
            Some(g) => if let Some(ui) = &g.ui { ui.send(r#"{"e":"toggle"}"#, &[]); },
            None => self.call_app("chat"),
        }
    }

    fn call_app(&mut self, why: &str) {
        if self.guest.is_some() { return; }
        self.save_care(); // it goes on from there
        // the chat is run by this program itself (js.rs); painting the pet needs today's window
        let ui = if why == "paint" || env::var_os("BLOOP_OLD_CHAT").is_some() { None } else { talk::Line::open().map(Rc::new) };
        let me = env::current_exe().ok();
        let mut cmd = if let (Some(_), Some(me)) = (&ui, &me) { let mut c = quietly(Command::new(me)); c.arg("--brain"); c } else { let Some(app) = &self.app else { return }; app.start() };
        cmd.arg(format!("--companion={why}"))
            .arg(format!("--at={},{}", (self.x / self.dpi).round(), (self.y / self.dpi + GAP).round()));
        if self.own_data { cmd.arg(format!("--user-data-dir={}", self.data.display())); }
        let voice = talk::Line::open();
        if let Some(v) = &voice { cmd.arg(format!("--pipe={}", v.name)); }
        if let Some(me) = &me { cmd.arg(format!("--helper={}", me.display())); } // see hands.rs
        // For automated tests of the chat window
        if let Ok(port) = env::var("BLOOP_DEBUG_PORT") { cmd.arg(format!("--remote-debugging-port={port}")); }
        if ui.is_none() && why == "remarks" { return; } // not worth today's window
        if let Some(u) = &ui { cmd.arg(format!("--ui={}", u.name)); }
        let Ok(mut child) = cmd.stdout(Stdio::piped()).spawn() else { return };
        let (tx, lines) = channel();
        if let Some(out) = child.stdout.take() {
            std::thread::spawn(move || for line in BufReader::new(out).lines().map_while(Result::ok) {
                if let Some(l) = line.strip_prefix("bloop:") { let _ = tx.send(l.to_string()); }
            });
        }
        let quiet = ui.is_some() && why != "chat"; // nothing to see until it has something to say
        self.guest = Some(Guest { child, lines, on_screen: false, voice, ui, ready: false, leaving: false });
        if quiet { return; }
        self.hush();
        if self.perch.is_some() || self.hop.is_some() { self.drop_down(); }
        self.enter("think", 60_000);
    }

    fn check_guest(&mut self) {
        let Some(g) = &mut self.guest else { return };
        let mut back = None;
        let mut page = vec![];
        while let Ok(line) = g.lines.try_recv() {
            if g.ui.is_some() && !line.starts_with("talk ") { page.push(line); continue; }
            let mut words = line.split(' ');
            match words.next() {
                Some("ready") => { g.on_screen = true; unsafe { ShowWindow(self.win, SW_HIDE); } }
                // hold-to-talk was switched in Settings
                Some("talk") => self.key = if words.next() == Some("on") { self.key.take().or_else(talk::Key::copilot) } else { None },
                Some("at") => back = Some((words.next().and_then(|n| n.parse::<f64>().ok()), words.next().and_then(|n| n.parse::<f64>().ok()))),
                _ => {}
            }
        }
        let status = g.child.try_wait();
        let gone = !matches!(status, Ok(None));
        let ours = g.ui.is_some();
        for line in page { self.hear_page(&line); }
        let Some(g) = &mut self.guest else { return };
        // It left without handing back and without crashing: "Quit Bloop" was chosen there.
        let quit = back.is_none() && (g.on_screen || ours && !g.leaving) && matches!(status, Ok(Some(s)) if s.success());
        if let Some((Some(x), Some(y))) = back {
            self.x = x * self.dpi;
            self.y = (y - GAP) * self.dpi;
            self.come_back();
        }
        if quit { self.guest = None; unsafe { PostQuitMessage(0); } return; }
        if gone {
            if ours { self.chat_gone(matches!(status, Ok(Some(s)) if s.success())); }
            self.guest = None;
            self.read_state(); // settings, look, reminders: read once the app has written them all
            if !ours { self.come_back(); }
            self.refresh_frames();
            if let Some(why) = self.after.take() { self.call_app(why); }
        }
    }

    // ---- our own chat window ----

    /// Something from the page that headless.js keeps.
    fn hear_page(&mut self, line: &str) {
        let (what, rest) = line.split_once(' ').unwrap_or((line, ""));
        let word = || serde_json::from_str::<String>(rest).unwrap_or_default();
        match what {
            "view" => if let Ok(v) = serde_json::from_str::<Value>(rest) { self.show_page(&v); },
            "ready" => {
                if let Some(g) = &mut self.guest { g.ready = true; }
                if let Some(p) = &self.last_ping { self.tell_page(p.clone()); }
            }
            "remarks" => {
                self.remarks = serde_json::from_str(rest).unwrap_or_default();
                if !self.remarks.is_empty() { (self.next_ask, self.next_remark) = (0, self.now() + 1500); } // the first one now
            }
            "bye" => if let Some(g) = &mut self.guest { g.leaving = true; },
            "paint" => self.after = Some("paint"),
            "pose" => { self.pose = rest.into(); if self.press.is_none() { self.enter(rest, 60_000); } }
            "mouth" => self.talk_until = if rest == "1" { u64::MAX } else { 0 },
            "say" => { let t = word(); if !t.is_empty() { self.peek_out(9500); self.say(&t, 3_600_000); } else if self.words.is_some() && !self.counting { self.hush(); } }
            "pomo" => if !rest.is_empty() && (self.words.is_none() || self.counting) { self.say(rest, 1600); self.talk_until = 0; self.counting = true; },
            "working" => {
                self.working = rest == "1";
                if self.working && !self.chatting { self.say("Working on it. Right-click me to stop.", 4000); }
            }
            "notify" => self.notify(&word()),
            "saved" => {
                self.read_state();
                self.refresh_frames();
                let (w, h) = self.chat_size();
                chat::with(|c| c.resize(w, h));
            }
            "dialog" => {
                self.dialog = rest == "1";
                unsafe {
                    if let (true, Some(g)) = (self.dialog, &self.guest) { AllowSetForegroundWindow(g.child.id()); }
                    if self.dialog { chat::with(|c| SetWindowPos(c.win, HWND_NOTOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE)); }
                }
            }
            "blur" => unsafe {
                // the program the user had before, so that what Bloop types goes there
                let mut w = GetForegroundWindow();
                if chat::with(|c| c.win) != Some(w) { return; }
                while { w = GetWindow(w, GW_HWNDNEXT); !w.is_null() } {
                    if IsWindowVisible(w) != 0 && IsIconic(w) == 0 && GetWindowLongW(w, GWL_EXSTYLE) as u32 & (WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) == 0 && GetWindowTextLengthW(w) > 0 { SetForegroundWindow(w); break; }
                }
            },
            "play" => self.play(hands::unb64(rest)),
            _ => {}
        }
    }

    fn show_page(&mut self, v: &Value) {
        if v["open"] == true && !self.chatting {
            let Some(line) = self.guest.as_ref().and_then(|g| g.ui.clone()) else { return };
            self.hush();
            if self.perch.is_some() || self.hop.is_some() { self.drop_down(); }
            self.chatting = chat::Chat::open(self.chat_spot(), self.chat_size(), self.dpi as f32, line, self.set.on_top);
        }
        chat::with(|c| c.show(v));
        if v["open"] == false && self.chatting {
            chat::close();
            self.chatting = false;
            self.enter("happy", 1600);
        }
    }

    /// The chat stands on the pet: where, how high it can be, and how much of today's window the pet takes.
    fn chat_spot(&self) -> (POINT, i32, f32) {
        let gap = 14.0 * self.dpi;
        let pet = self.size().1;
        (POINT { x: self.x as i32, y: (self.y - pet - gap) as i32 }, (self.floor() - pet - gap) as i32 - self.work_area().top, (pet / self.dpi) as f32 + 24.0)
    }
    fn chat_size(&self) -> (f32, f32) {
        let num = |k: &str, or: f64, min: f64| self.state["settings"][k].as_f64().unwrap_or(or).max(min) as f32;
        (num("chatW", 360.0, 320.0), num("chatH", 580.0, 420.0))
    }

    fn chat_gone(&mut self, well: bool) {
        chat::close();
        let was = std::mem::take(&mut self.chatting);
        (self.working, self.dialog) = (false, false);
        self.talk_until = 0;
        if was || !well { self.enter("happy", 1600); }
        if was { self.next_ask = 0; } // an AI may have been set up
        if !well { self.say("My chat stopped by itself. Click me to open it again.", 6000); }
    }

    fn come_back(&mut self) {
        if self.guest.as_ref().is_some_and(|g| !g.on_screen) { return; }
        if let Some(g) = &mut self.guest { g.on_screen = false; }
        self.enter("happy", 1600);
        self.drop_down();
        self.shown = None;
    }

    fn check_due(&mut self) {
        let now = unix_ms();
        let schedule = read_json(&self.data.join("memory/schedule.json"));
        if brain::next_due(&self.state, &schedule).is_some_and(|at| at <= now) || brain::pomo_running(&self.state, now) { self.call_app("due"); }
    }

    // ---- every tick ----

    fn tick(&mut self) {
        self.check_guest();
        self.check_baker();
        let now = self.now();
        self.hear_talk(now);
        let away = self.guest.as_ref().is_some_and(|g| g.on_screen);
        self.ear.want(self.set.listen && !away, self.set.mic);
        if away || self.frames.is_none() {
            if self.panel.is_some() { self.hide_panel(); }
            self.set_timer(if self.key.is_some() { 50 } else { 150 });
            return;
        }
        self.dance(now);
        self.grow_hungry(now);
        self.feel_typing(now);
        self.hear_agents(now);
        if now - self.last_look >= 120 { self.last_look = now; self.look_around(now); }
        if self.press.as_ref().is_none_or(|p| !p.moved) { self.behave(now); }
        if self.guest.is_none() && now - self.last_due >= 5000 { self.last_due = now; self.check_due(); }
        if self.press.is_none() && self.set.roam && self.perch.is_some() && now - self.last_scan >= 4000 { self.scan(); }
        self.tuck_in(now);
        self.chat_a_little(now);
        self.show_pin();
        if self.stretch.0 > 0 && now >= self.stretch.1 { self.stretch.0 = 0; }
        self.draw(now);
        if self.chatting { let s = self.chat_spot(); chat::with(|c| c.place(s.0, s.1, s.2)); }
        if self.set.on_top && now - self.last_top >= 300 {
            self.last_top = now;
            let raise = |win| unsafe { SetWindowPos(win, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); };
            for win in [self.win, self.bubble, self.panel_win] { raise(win); }
            if !self.dialog && !chat::asking() { chat::with(|c| raise(c.win)); }
        }
        let moving = ["walk", "zoomies", "chase"].contains(&self.brain.state.as_str());
        self.set_timer(if self.fall.is_some() || self.hop.is_some() || self.press.is_some() { 16 } else if moving || self.dancing { 33 } else { 50 });
    }

    fn set_timer(&mut self, ms: u32) {
        if self.timer != ms { self.timer = ms; unsafe { SetTimer(self.win, 1, ms, None); } }
    }

    fn behave(&mut self, now: u64) {
        if let Some(h) = &self.hop {
            let t = ((now - h.since) as f64 / 650.0).min(1.0);
            self.x = h.from.0 + (h.to.0 - h.from.0) * t;
            self.y = (1.0 - t) * (1.0 - t) * h.from.1 + 2.0 * (1.0 - t) * t * h.bend + t * t * h.to.1;
            self.last_step = now;
            if t >= 1.0 { self.perch = h.ledge; self.hop = None; }
            return;
        }
        if let Some(v) = self.fall {
            let steps = ((now - self.last_step) as f64 / 16.0).clamp(0.5, 4.0);
            self.last_step = now;
            let v = v + 1.2 * steps;
            self.walk_in();
            let floor = self.floor();
            let gap = GAP * self.dpi;
            let to = (self.y + v * steps * self.dpi).min(floor);
            let ledge = perches::landing(&self.ledges, self.x, self.y + gap, to + gap);
            self.y = ledge.map_or(to, |l| self.on(l.y));
            self.fall = Some(v);
            if ledge.is_some() || self.y >= floor {
                self.perch = ledge;
                self.fall = None;
                if self.brain.state == "drag" { self.enter("happy", 1600); }
            }
            return;
        }
        if self.chatting && now >= self.brain.until { let pose = self.pose.clone(); self.enter(&pose, 60_000); }
        if now >= self.brain.until {
            let mut t: SYSTEMTIME = unsafe { zeroed() };
            unsafe { GetLocalTime(&mut t); }
            if self.dancing { self.enter("groove", 5000); } else if self.agents.busy() && !self.chatting { self.enter("think", 600_000); } else { self.brain.next(now, t.wHour as u32, &self.set); }
            if self.brain.state == "jump" { self.try_hop(); }
        }
        let speed = match self.brain.state.as_str() { "walk" => 3.0, "zoomies" => 9.0, "chase" => 5.0, _ => { self.last_step = now; return; } };
        let steps = ((now - self.last_step) as f64 / 33.0).clamp(0.0, 3.0);
        self.last_step = now;
        if self.brain.state == "chase" {
            let dx = cursor_pos().x as f64 - self.x;
            if dx.abs() < self.size().0 * 0.3 { self.enter("happy", 1600); return; }
            self.brain.dir = if dx > 0.0 { 1 } else { -1 };
        }
        let step = (speed * self.set.speed).round().max(1.0) * steps * self.dpi;
        if self.walk(self.brain.dir as f64 * step) && self.brain.state != "chase" { self.brain.dir = -self.brain.dir; }
    }

    /// Back inside the screen, without touching the height.
    fn walk_in(&mut self) { let y = self.y; self.walk(0.0); self.y = y; }

    fn look_around(&mut self, now: u64) {
        let c = cursor_pos();
        if let Some((p, t)) = self.cursor {
            let speed = far(c, p) / self.dpi / ((now - t) as f64 / 1000.0).max(0.05);
            if speed > 2600.0 && now - self.last_hunt > 25_000 && self.brain.calm() && self.set.wander && !self.set.peek && self.press.is_none() && self.fall.is_none() && self.hop.is_none() && !self.chatting {
                self.last_hunt = now;
                self.enter("chase", 5000);
            }
        }
        self.cursor = Some((c, now));
        let (dx, dy) = ((c.x as f64 - self.x) / self.dpi, (c.y as f64 - (self.y - self.size().1 * 0.75)) / self.dpi);
        let ex = if dx.abs() > 50.0 { dx.signum() as i32 * self.brain.dir } else { 0 }; // mirrored when facing left
        let ey = if dy.abs() > 40.0 { dy.signum() as i32 } else { 0 };
        self.eyes = ((ey + 1) * 3 + ex + 1) as usize;
        if self.set.idle_sleep_min > 0.0 {
            let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
            let away = unsafe { GetLastInputInfo(&mut last); GetTickCount().wrapping_sub(last.dwTime) } as f64 / 1000.0;
            if !self.asleep_alone && !self.dancing && away >= self.set.idle_sleep_min * 60.0 && self.guest.is_none() {
                self.asleep_alone = true;
                self.away_since = unix_ms().saturating_sub((away * 1000.0) as u64);
                self.enter("sleep", 8 * 3600 * 1000);
            } else if self.asleep_alone && away < 6.0 {
                self.asleep_alone = false;
                if self.brain.state == "sleep" { self.enter("happy", 1700); }
                let min = (unix_ms().saturating_sub(self.away_since) as f64 / 60_000.0).round();
                if self.guest.is_none() { self.say(&format!("{}welcome back. You were away {min} min.", self.name()), 5000); }
            }
        }
    }

    fn draw(&mut self, now: u64) {
        let (Some(frames), Some(canvas)) = (&mut self.frames, &mut self.canvas) else { return };
        let state = if self.brain.state == "idle" && now < self.talk_until { "talk" } else { self.brain.state.as_str() };
        let variant = match state { "idle" | "walk" | "chase" => self.eyes, "drag" => self.stretch.0, "groove" => bounce(now - self.beat.0, self.beat.1, self.beat.2), _ => 0 };
        let id = frames.at(state, variant, now - self.brain.since);
        let left = self.brain.dir < 0;
        let pet = frames.pet;
        let to = POINT { x: (self.x - pet[2] as f64 / 2.0).round() as i32 - pet[0], y: self.y.round() as i32 - pet[1] - pet[3] };
        if self.shown == Some((id, left)) {
            unsafe {
                let mut r: RECT = zeroed();
                GetWindowRect(self.win, &mut r);
                if (r.left, r.top) != (to.x, to.y) { SetWindowPos(self.win, null_mut(), to.x, to.y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE); }
            }
            return;
        }
        let Ok((pic, px)) = frames.load(id) else { return };
        let w = canvas.w;
        let hit = (1.0 / self.set.opacity).ceil() as u32; // still there after the window's own opacity
        frames::compose(canvas.pixels(), w, pet, pic, &px, left, hit);
        if canvas.show(self.win, to, self.set.opacity) {
            if self.shown.is_none() { unsafe { ShowWindow(self.win, SW_SHOWNOACTIVATE); } }
            self.shown = Some((id, left));
        }
    }

    // ---- mouse ----

    fn mouse_down(&mut self) {
        let c = cursor_pos();
        self.press = Some(Press { start: c, last: c, origin: (self.x, self.y), moved: false, turns: vec![], sign: 0, shook: false });
        unsafe { SetCapture(self.win); }
        self.set_timer(16);
    }

    fn mouse_move(&mut self) {
        let now = self.now();
        let c = cursor_pos();
        let Some(p) = &mut self.press else { return self.stroke(c, now) };
        if !p.moved && far(c, p.start) > 5.0 * self.dpi {
            p.moved = true;
            self.fall = None;
            self.hop = None;
            self.perch = None;
            self.brain.enter("drag", now, 60_000);
        }
        if !p.moved { return; }
        self.x = p.origin.0 + (c.x - p.start.x) as f64;
        self.y = p.origin.1 + (c.y - p.start.y) as f64;
        self.stretch = (((far(c, p.last) / self.dpi / 6.0).round() as usize).min(3), now + 120);
        let dx = c.x - p.last.x;
        p.last = c;
        if dx.abs() as f64 > 3.0 * self.dpi {
            if p.sign != 0 && dx.signum() != p.sign { p.turns.push(now); }
            p.sign = dx.signum();
            p.turns.retain(|t| now - t < 700);
            if p.turns.len() >= 5 { p.shook = true; }
        }
        self.draw(now);
    }

    fn mouse_up(&mut self) {
        let Some(p) = self.press.take() else { return };
        unsafe { ReleaseCapture(); }
        if p.moved {
            self.last_step = self.now();
            self.drop_down();
            if self.set.roam { self.scan(); } // there may be something to land on
            if self.set.peek { self.set_peek(false); } // pulled out of its corner
            if p.shook { self.enter("wobble", 950); self.say("Whoa. Dizzy.", 2500); } else { self.enter("happy", 1600); }
        } else if self.brain.state == "sleep" {
            self.asleep_alone = false;
            self.enter("happy", 1600);
            self.say("Huh? I'm up. I'm up.", 2500);
        } else {
            self.toggle_chat();
        }
    }

    /// The cursor moves over the pet: a greeting the first time, purring when its head is stroked.
    fn stroke(&mut self, c: POINT, now: u64) {
        let (w, h) = self.size();
        let entered = self.hover.is_none();
        let last = self.hover.replace(c);
        if entered {
            let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: self.win, dwHoverTime: 0 };
            unsafe { TrackMouseEvent(&mut track); }
            if self.set.antics && self.brain.state == "idle" && (self.last_greet == 0 || now - self.last_greet > 150_000) {
                self.last_greet = now;
                self.enter("wave", 2400);
            }
        }
        let head = (c.y as f64) < self.y - h * 0.52 && (c.x as f64 - self.x).abs() < w * 0.385;
        if !head || now - self.petted.1 > 900 { self.petted.0 = 0.0; }
        if head { if let Some(l) = last { self.petted.0 += far(c, l) / self.dpi; } }
        self.petted.1 = now;
        if self.petted.0 > 140.0 && self.brain.state != "think" {
            if self.brain.state == "purr" { self.brain.until = now + 1600; } else { self.enter("purr", 1600); self.petted(now); }
        }
    }

    fn menu(&mut self) {
        unsafe {
            let m = CreatePopupMenu();
            if self.working { AppendMenuW(m, MF_STRING, MENU_STOP, wide("Stop what you are doing").as_ptr()); }
            let feed = if self.set.care { format!("Feed me  ({})", self.care.mood()) } else { "Feed me".into() };
            for (id, text) in [(MENU_CHAT, "Chat and settings"), (MENU_FEED, &feed), (MENU_PLAY, "Play ball"), (MENU_PEEK, "Peek mode"), (MENU_NAP, "Take a nap"), (MENU_QUIT, "Quit Bloop")] {
                AppendMenuW(m, if id == MENU_PEEK && self.set.peek { MF_STRING | MF_CHECKED } else { MF_STRING }, id, wide(text).as_ptr());
            }
            let c = cursor_pos();
            SetForegroundWindow(self.win); // or the menu would not close when you click elsewhere
            let pick = TrackPopupMenu(m, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, c.x, c.y, 0, self.win, null()) as usize;
            DestroyMenu(m);
            match pick {
                MENU_CHAT => self.toggle_chat(),
                MENU_STOP => if let Some(ui) = self.guest.as_ref().and_then(|g| g.ui.as_ref()) { ui.send(r#"{"e":"panic"}"#, &[]); },
                MENU_FEED => self.menu_action("feed", "eat", Self::feed),
                MENU_PLAY => self.menu_action("play", "play", Self::play_ball),
                MENU_PEEK => self.set_peek(!self.set.peek),
                MENU_NAP => self.enter("sleep", 10 * 60 * 1000),
                MENU_QUIT => PostQuitMessage(0),
                _ => {}
            }
        }
    }
}

/// Which dancing pose shows a bounce `ms` after a beat. The heights are BOUNCE in rust/bake/main.js; the curve is beatbob in style.css.
fn bounce(ms: u64, high: f64, right: bool) -> usize {
    const HEIGHTS: [f64; 5] = [0.0, 1.0, 2.0, 3.5, 5.0];
    let part = match ms { 0..24 => 0.0, 24..48 => 1.0 / 3.0, 48..72 => 2.0 / 3.0, 72..128 => 1.0, 128..184 => 2.0 / 3.0, 184..240 => 1.0 / 3.0, _ => 0.0 };
    let near = (0..HEIGHTS.len()).min_by(|a, b| (HEIGHTS[*a] - high * part).abs().total_cmp(&(HEIGHTS[*b] - high * part).abs())).unwrap_or(0);
    if near == 0 { 0 } else { near * 2 - 1 + right as usize }
}

/// JSON equality that does not mind 1 and 1.0 being written differently.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
        (Value::Array(a), Value::Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b)),
        (Value::Object(a), Value::Object(b)) => a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).is_some_and(|w| same(v, w))),
        _ => a == b,
    }
}

fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }

static PET: AtomicPtr<Pet> = AtomicPtr::new(null_mut());

unsafe extern "system" fn on_message(win: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // Some calls below send messages back here before they return, and the menu runs its own message loop; taking the pointer
    // away meanwhile keeps `Pet` borrowed only once.
    if !matches!(msg, WM_TIMER | WM_MOUSEWHEEL | WM_LBUTTONDOWN | WM_MOUSEMOVE | WM_LBUTTONUP | WM_CAPTURECHANGED | WM_MOUSELEAVE | WM_RBUTTONUP | WM_HOTKEY | WM_TRAY | WM_CALL) {
        if msg == WM_DESTROY { PostQuitMessage(0); }
        return DefWindowProcW(win, msg, w, l);
    }
    let pet = PET.swap(null_mut(), Relaxed);
    if pet.is_null() { return DefWindowProcW(win, msg, w, l); }
    let p = &mut *pet;
    if win == p.panel_win {
        p.use_panel(msg, l as i16 as i32, (l >> 16) as i16 as i32);
        PET.store(pet, Relaxed);
        return 0;
    }
    match msg {
        WM_TIMER => p.tick(),
        WM_LBUTTONDOWN => p.mouse_down(),
        WM_MOUSEMOVE => p.mouse_move(),
        WM_LBUTTONUP => p.mouse_up(),
        // another window took the mouse mid-drag: let go instead of following it forever
        WM_CAPTURECHANGED => if p.press.take().is_some_and(|x| x.moved) { p.fall = Some(0.0); },
        WM_MOUSELEAVE => p.hover = None,
        WM_MOUSEWHEEL => if p.typing.is_none() { talk::WHEEL.fetch_add(1, Relaxed); }, // scrolling on the pet itself always counts
        WM_RBUTTONUP => p.menu(),
        WM_HOTKEY => p.toggle_chat(),
        WM_CALL => if !p.chatting { p.toggle_chat(); },
        WM_TRAY => match l as u32 { WM_RBUTTONUP => p.menu(), WM_LBUTTONUP => p.toggle_chat(), _ => {} },
        _ => {}
    }
    PET.store(pet, Relaxed);
    0
}

unsafe extern "system" fn on_bubble(win: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_LBUTTONUP { ShowWindow(win, SW_HIDE); }
    DefWindowProcW(win, msg, w, l)
}

fn main() {
    if env::args().any(|a| a == "--hands") { return hands::run(); }
    if env::args().any(|a| a == "--brain") { return js::run(); }
    let own = env::args().find_map(|a| a.strip_prefix("--data=").map(PathBuf::from)); // a separate profile, for tests
    let data = own.clone().unwrap_or_else(|| PathBuf::from(env::var_os("APPDATA").unwrap_or_default()).join("bloop-desktop-pet"));
    unsafe {
        if own.is_none() {
            CreateMutexW(null(), 0, wide("bloop-pet-rust").as_ptr());
            if GetLastError() == ERROR_ALREADY_EXISTS {
                // started twice: the one that runs opens its chat
                let pet = FindWindowW(wide("BloopPet").as_ptr(), null());
                let mut id = 0;
                GetWindowThreadProcessId(pet, &mut id);
                AllowSetForegroundWindow(id);
                PostMessageW(pet, WM_CALL, 0, 0);
                return;
            }
        }
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let inst = GetModuleHandleW(null());
        let window = |class: &str, on: WNDPROC| {
            let class = wide(class);
            let mut wc: WNDCLASSW = zeroed();
            wc.lpfnWndProc = on;
            wc.hInstance = inst;
            wc.lpszClassName = class.as_ptr();
            wc.hCursor = LoadCursorW(null_mut(), IDC_HAND);
            RegisterClassW(&wc);
            CreateWindowExW(WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, class.as_ptr(), wide("Bloop").as_ptr(), WS_POPUP, 0, 0, 1, 1, null_mut(), null_mut(), inst, null())
        };
        let (win, bubble, panel_win) = (window("BloopPet", Some(on_message)), window("BloopBubble", Some(on_bubble)), window("BloopPanel", Some(on_message)));
        if win.is_null() || bubble.is_null() || panel_win.is_null() { return; }
        // shortcut: the main screen's scaling is used everywhere, so the pet is a little big or small on a second screen that differs; redraw per screen if that bothers anyone
        let dpi = GetDpiForSystem() as f64 / 96.0;
        let mut pet = Box::new(Pet {
            win, started: Instant::now() - Duration::from_secs(1), dpi, data, app: find_app(), own_data: own.is_some(), state: Value::Null, set: Settings::read(&Value::Null),
            frames: None, canvas: None, shown: None, brain: Brain::new(unix_ms()), x: 0.0, y: 0.0, fall: None, hop: None, ledges: vec![], perch: None, last_scan: 0,
            bubble, words: None, words_until: 0, talk_until: 0, later: None, quipped: 0, next_stretch: 0, next_water: 0, next_remark: 0, remarks: vec![], next_ask: 0, care: Care::read(&Value::Null, unix_ms()), care_dirty: false, care_saved: 0, last_hungry: 0, purrs: (0, 0),
            pings: channel(), agents: Agents::default(), follow: None, last_ping: None, typing: None, keys: vec![], tucked: false, out_until: 0, pin: None, pinned: false, press: None, stretch: (0, 0), eyes: 4,
            cursor: None, last_look: 0, last_step: 0, last_top: 0, last_due: 0, last_hunt: 0, last_greet: 0, hover: None, petted: (0.0, 0), asleep_alone: false, away_since: 0,
            guest: None, key: None, said: None, ear: music::Listening::start(), remote: media::Remote::start(), dancing: false, beats: 0, beat: (0, 0.0, false), last_music: 0,
            panel_win, panel: None, pretend: None, sliding: None, baker: None, quick: false, bake_failed: false, chatting: false, pose: String::new(), working: false, dialog: false, counting: false, after: None, sound: vec![], timer: 0,
        });
        agents::listen(pet.pings.0.clone());
        pet.read_state();
        pet.load_frames("pet-frames.bin");
        pet.refresh_frames();
        let wa = pet.work_area();
        pet.x = wa.left as f64 + (wa.right - wa.left) as f64 * 0.7;
        pet.y = pet.floor();
        pet.enter("happy", 1700);
        let open = pet.state["todos"].as_array().map_or(0, |t| t.iter().filter(|t| t["done"] != true).count());
        let name = pet.state["name"].as_str().filter(|n| !n.is_empty()).map_or(String::new(), |n| format!(", {n}"));
        let todo = if open > 0 { format!(" {open} thing{} on your to-do list.", if open > 1 { "s" } else { "" }) } else { String::new() };
        let hello = if pet.state["seenWelcome"] == true { format!("Welcome back{name}.{todo}") } else { "Hi. I'm Bloop. Make yourself at home. Click me to chat.".into() };
        pet.later = Some((pet.now() + 900, None, hello, 5000));
        pet.quipped = pet.brain.since;
        pet.tray(NIM_ADD, "");
        RegisterHotKey(win, 1, MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT, 'P' as u32);
        let pet = Box::into_raw(pet);
        (*pet).set_timer(50);
        PET.store(pet, Relaxed);
        let mut m: MSG = zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 { TranslateMessage(&m); DispatchMessageW(&m); }
        // Quit while the chat is open closes it too, once it has nothing left to do; today's app saves as it goes.
        PET.store(null_mut(), Relaxed);
        let mut pet = Box::from_raw(pet);
        pet.save_care();
        pet.tray(NIM_DELETE, "");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounces_up_and_back() {
        assert_eq!(bounce(0, 4.0, true), 0);
        assert_eq!(bounce(80, 2.0, false), 3); // 2 px up, swayed left
        assert_eq!(bounce(80, 6.0, true), 8); // the highest pose, swayed right
        assert_eq!(bounce(500, 6.0, true), 0);
    }
}
