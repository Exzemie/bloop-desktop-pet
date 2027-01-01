//! The chat window: draws the page headless.js keeps, and tells it what the user does. Typing happens in Windows' own text box,
//! so other languages, emoji, undo and the clipboard work as everywhere else. All sizes are CSS pixels unless said otherwise.
//! What is drawn here is told to screen readers by uia.rs.
use crate::{
    canvas::{self, Rgb},
    ink::{Ink, Rect, Run, Style, Text, Theme, C, PLAIN},
    rows::{self, Act, Drawn, Item},
    talk::Line,
    uia::{self, News}, wide,
};
use serde_json::{json, Value};
use std::{
    cell::Cell,
    collections::HashMap,
    mem::zeroed,
    ptr::{null, null_mut},
    rc::Rc,
    sync::atomic::{AtomicPtr, Ordering::Relaxed},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::{Dwm::*, Gdi::*},
    System::{DataExchange::*, LibraryLoader::GetModuleHandleW, Memory::*},
    UI::{Controls::{Dialogs::*, *}, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

const HEAD: f32 = 47.0;
const PAD: f32 = 14.0;
const POP_ROW: f32 = 24.0;
const WM_COMMIT: u32 = WM_APP + 2;
const WM_NEWS: u32 = WM_APP + 4;
const WM_PRESS: u32 = WM_APP + 5;
/// Things that are not on the page: ids no node has.
const MODEL: u64 = u64::MAX;
const GEAR: u64 = u64::MAX - 1;
const CLOSE: u64 = u64::MAX - 2;
const SEND: u64 = u64::MAX - 3;

/// A list of messages or settings, laid out for one width.
#[derive(Default)]
struct List { order: Vec<u64>, nodes: HashMap<u64, Value>, drawn: HashMap<u64, Drawn>, tops: Vec<f32>, total: f32, scroll: f32, setting: bool }

impl List {
    fn take(&mut self, v: &Value) {
        for n in v["set"].as_array().into_iter().flatten() {
            let id = n["i"].as_u64().unwrap_or(0);
            self.drawn.remove(&id);
            self.nodes.insert(id, n.clone());
        }
        self.order = v["order"].as_array().into_iter().flatten().filter_map(Value::as_u64).collect();
        let keep: std::collections::HashSet<u64> = self.order.iter().copied().collect();
        self.nodes.retain(|i, _| keep.contains(i));
        self.drawn.retain(|i, _| keep.contains(i));
    }
    fn lay_out(&mut self, ink: &Ink, width: f32) {
        let gap = if self.setting { 0.0 } else { 10.0 };
        self.tops.clear();
        let mut y = PAD;
        for (n, id) in self.order.iter().enumerate() {
            let Some(node) = self.nodes.get(id) else { self.tops.push(y); continue };
            let d = self.drawn.entry(*id).or_insert_with(|| rows::row(ink, node, width, self.setting, n == 0));
            self.tops.push(y);
            y += d.h + gap;
        }
        self.total = y - gap + PAD;
    }
    /// The rows that can be seen, with the top of each in the window.
    fn seen(&self, view: Rect) -> impl Iterator<Item = (usize, f32, &Drawn)> {
        self.order.iter().enumerate().filter_map(move |(n, id)| {
            let (d, y) = (self.drawn.get(id)?, view.y + self.tops.get(n)? - self.scroll);
            (y + d.h > view.y && y < view.y + view.h).then_some((n, y, d))
        })
    }
}

/// A place in the text: row, item in it, letter.
type Spot = (usize, usize, u32);

/// Text being typed into a setting: row and hit it belongs to, and Windows' text box over it with its name for screen readers.
struct Field { at: (usize, usize), win: HWND, name: HWND, area: bool }

/// One thing in the window, for uia.rs: the status, one of the ids above, a row's text, or a control in a row.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Part { Status, Own(u64), Row(u64), Hit(u64, usize) }
pub enum Kind { Text, Heading, Button, Switch(bool), Choice(String), Color(String), Field { value: String, secret: bool }, Range { now: f64, min: f64, max: f64, step: f64 } }
/// `on_screen`: left, top, width, height in pixels.
pub struct About { pub kind: Kind, pub name: String, pub on_screen: [f64; 4], pub seen: bool }

enum Drag { Text, Bar(f32), Slide { id: u64, r: Rect, min: f64, max: f64, step: f64, sent: String }, Size { from: POINT, w: f32, h: f32, dx: f32, dy: f32 } }

/// What must wait until `Chat` is no longer borrowed, because Windows calls back into this window meanwhile.
enum Then { Nothing, Menu { id: u64, at: Rect, list: Vec<(String, String)>, now: String }, Color { id: u64, now: String } }

pub struct Chat {
    pub win: HWND,
    edit: HWND,
    font: HFONT,
    ink: Ink,
    theme: Theme,
    k: f32,
    pub w: f32,
    pub h: f32,
    line: Rc<Line>,
    head: Value,
    busy: bool,
    hint: String,
    commands: Vec<[String; 3]>,
    msgs: List,
    rows: List,
    settings: bool,
    /// Stay at the newest message while more text comes in.
    stick: bool,
    hot: u64,
    /// What the Tab key has reached, as a place in `targets()`.
    focus: Option<usize>,
    picked: Option<(Spot, Spot)>,
    drag: Option<Drag>,
    pop: Vec<usize>,
    pop_at: usize,
    pop_top: usize,
    sent: Vec<String>,
    walk: Option<usize>,
    field: Option<Field>,
    box_h: f32,
    box_at: [i32; 4],
    blink: bool,
    /// How many rows there were at the last change.
    rows_shown: usize,
    /// The newest message a screen reader was told about, and the last command.
    read_to: u64,
    read_cmd: Option<usize>,
    to_press: Option<Part>,
    /// Where it stands (bottom middle, screen pixels), the most it can be high there, and the pet's own height.
    at: (POINT, i32, f32),
}

static CHAT: AtomicPtr<Chat> = AtomicPtr::new(null_mut());
thread_local! {
    /// Colors and brush of the text boxes, and Windows' own handler of them: asked for while `Chat` may be in use.
    static BOX: Cell<(COLORREF, COLORREF, HBRUSH, WNDPROC)> = const { Cell::new((0, 0, null_mut(), None)) };
    /// A menu or color picker is open: nothing may be raised above it.
    static ASKING: Cell<bool> = const { Cell::new(false) };
}
pub fn asking() -> bool { ASKING.get() }

/// Runs `f` with the open chat, unless there is none or it is already in use.
pub fn with<T>(f: impl FnOnce(&mut Chat) -> T) -> Option<T> {
    let p = CHAT.swap(null_mut(), Relaxed);
    if p.is_null() { return None; }
    let out = f(unsafe { &mut *p });
    CHAT.store(p, Relaxed);
    Some(out)
}
pub fn close() {
    let p = CHAT.swap(null_mut(), Relaxed);
    if p.is_null() { return; }
    let c = unsafe { Box::from_raw(p) };
    if uia::listening() { uia::leave(c.win as isize); }
    unsafe { DestroyWindow(c.win); DeleteObject(c.font); DeleteObject(BOX.get().2); }
    BOX.set((0, 0, null_mut(), BOX.get().3));
}

fn colorref(c: Rgb) -> COLORREF { c[0] as u32 | (c[1] as u32) << 8 | (c[2] as u32) << 16 }
fn down(k: VIRTUAL_KEY) -> bool { unsafe { GetKeyState(k as i32) < 0 } }
fn text_in(win: HWND) -> String {
    unsafe {
        let mut b = vec![0u16; GetWindowTextLengthW(win) as usize + 1];
        let n = GetWindowTextW(win, b.as_mut_ptr(), b.len() as i32);
        String::from_utf16_lossy(&b[..n as usize]).replace("\r\n", "\n")
    }
}
/// Windows' text boxes break lines with two characters.
fn boxed(s: &str) -> Vec<u16> { wide(&s.replace("\r\n", "\n").replace('\n', "\r\n")) }

fn copy(win: HWND, s: &str) {
    let text = boxed(s);
    unsafe {
        if OpenClipboard(win) == 0 { return; }
        EmptyClipboard();
        let m = GlobalAlloc(GMEM_MOVEABLE, text.len() * 2);
        if !m.is_null() {
            let to = GlobalLock(m);
            if !to.is_null() { std::ptr::copy_nonoverlapping(text.as_ptr(), to.cast(), text.len()); GlobalUnlock(m); }
            if SetClipboardData(13 /* CF_UNICODETEXT */, m).is_null() { GlobalFree(m); }
        }
        CloseClipboard();
    }
}

impl Chat {
    /// Opens the window standing at `at`, see there. `size`: of today's window, which also holds the pet.
    pub fn open(at: (POINT, i32, f32), size: (f32, f32), k: f32, line: Rc<Line>, top: bool) -> bool {
        close();
        uia::init();
        let theme: Theme = [[13; 3], [255; 3], [138; 3], [42; 3], [27; 3], [215, 25, 33]];
        let Ok(ink) = Ink::new(&theme, k, 1, 1) else { return false };
        unsafe {
            let inst = GetModuleHandleW(null());
            let class = wide("BloopChat");
            let mut wc: WNDCLASSW = zeroed();
            wc.style = CS_DBLCLKS;
            wc.lpfnWndProc = Some(on_message);
            wc.hInstance = inst;
            wc.lpszClassName = class.as_ptr();
            RegisterClassW(&wc);
            let win = CreateWindowExW(WS_EX_TOOLWINDOW | if top { WS_EX_TOPMOST } else { 0 }, class.as_ptr(), wide("Bloop chat").as_ptr(), WS_POPUP | WS_CLIPCHILDREN, 0, 0, 1, 1, null_mut(), null_mut(), inst, null());
            if win.is_null() { return false; }
            let round = DWMWCP_ROUND;
            DwmSetWindowAttribute(win, DWMWA_WINDOW_CORNER_PREFERENCE as u32, (&round as *const i32).cast(), 4);
            let dc = GetDC(win);
            let font = canvas::font(dc, 12.5 * k as f64);
            ReleaseDC(win, dc);
            let mut c = Box::new(Chat {
                win, edit: null_mut(), font, ink, theme, k, w: size.0 - 12.0, h: size.1 - at.2, line, head: Value::Null, busy: false, hint: String::new(), commands: vec![],
                msgs: List::default(), rows: List { setting: true, ..List::default() }, settings: false, stick: true, hot: 0, focus: None, picked: None, drag: None,
                pop: vec![], pop_at: 0, pop_top: 0, sent: vec![], walk: None, field: None, box_h: 38.0, box_at: [0; 4], blink: false, rows_shown: 0, read_to: 0, read_cmd: None, to_press: None, at,
            });
            c.dress();
            c.named("Message");
            c.edit = c.text_box(WS_VISIBLE | (ES_MULTILINE | ES_AUTOVSCROLL) as u32, font);
            c.place(at.0, at.1, at.2);
            CHAT.store(Box::into_raw(c), Relaxed);
            ShowWindow(win, SW_SHOW);
            SetForegroundWindow(win);
            with(|c| SetFocus(c.edit));
        }
        true
    }

    fn text_box(&self, style: u32, font: HFONT) -> HWND {
        unsafe {
            let e = CreateWindowExW(0, wide("EDIT").as_ptr(), null(), WS_CHILD | style, 0, 0, 10, 10, self.win, null_mut(), GetModuleHandleW(null()), null());
            SendMessageW(e, WM_SETFONT, font as usize, 0);
            SendMessageW(e, EM_LIMITTEXT, 0, 0);
            let mut b = BOX.get();
            let own = std::mem::transmute::<isize, WNDPROC>(SetWindowLongPtrW(e, GWLP_WNDPROC, on_box as *const () as isize));
            if b.3.is_none() { b.3 = own; BOX.set(b); }
            e
        }
    }

    /// Screen readers call a text box after the label made just before it. This one has no size.
    fn named(&self, name: &str) -> HWND { unsafe { CreateWindowExW(0, wide("STATIC").as_ptr(), wide(name).as_ptr(), WS_CHILD | WS_VISIBLE, 0, 0, 0, 0, self.win, null_mut(), GetModuleHandleW(null()), null()) } }

    /// Colors of what Windows draws for us: the edge and the text boxes.
    fn dress(&self) {
        unsafe {
            let edge = colorref(self.theme[C::Line as usize]);
            DwmSetWindowAttribute(self.win, DWMWA_BORDER_COLOR as u32, (&edge as *const u32).cast(), 4);
            let (bg, fg, old) = (colorref(self.theme[0]), colorref(self.theme[1]), BOX.get());
            BOX.set((bg, fg, CreateSolidBrush(bg), old.3));
            if !old.2.is_null() { DeleteObject(old.2); }
        }
    }

    fn px(&self, v: f32) -> i32 { (v * self.k).round() as i32 }
    /// The size of today's window was changed in the settings.
    pub fn resize(&mut self, w: f32, h: f32) {
        if self.drag.is_none() { (self.w, self.h) = (w - 12.0, h - self.at.2); let a = self.at; self.place(a.0, a.1, a.2); }
    }
    pub fn place(&mut self, at: POINT, most: i32, pet: f32) {
        self.at = (at, most, pet);
        unsafe {
            let mut info: MONITORINFO = zeroed();
            info.cbSize = size_of::<MONITORINFO>() as u32;
            GetMonitorInfoW(MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST), &mut info);
            let wa = info.rcWork;
            let w = self.px(self.w).min(wa.right - wa.left);
            let h = self.px(self.h).min(most).max(self.px(260.0));
            let (x, y) = ((at.x - w / 2).min(wa.right - w).max(wa.left), (at.y - h).min(wa.bottom - h).max(wa.top));
            let mut r: RECT = zeroed();
            GetWindowRect(self.win, &mut r);
            if (r.left, r.top, r.right, r.bottom) == (x, y, x + w, y + h) { return; }
            SetWindowPos(self.win, null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
            if (r.right - r.left, r.bottom - r.top) != (w, h) {
                self.fresh_ink(w, h);
                self.lay_out();
            }
        }
    }
    fn size(&self) -> (f32, f32) { let mut r: RECT = unsafe { zeroed() }; unsafe { GetClientRect(self.win, &mut r); } (r.right as f32 / self.k, r.bottom as f32 / self.k) }
    fn list(&self) -> &List { if self.settings { &self.rows } else { &self.msgs } }
    /// Where the messages or settings are.
    fn view(&self) -> Rect { let (w, h) = self.size(); Rect::new(0.0, HEAD, w, h - HEAD - if self.settings { 0.0 } else { self.box_h + 21.0 }) }

    /// Drawings and texts belong to one ink, so they go with it.
    fn fresh_ink(&mut self, w: i32, h: i32) {
        self.msgs.drawn.clear();
        self.rows.drawn.clear();
        if let Ok(i) = Ink::new(&self.theme, self.k, w, h) { self.ink = i; }
    }
    fn lay_out(&mut self) { self.arrange(); self.redraw(); }
    fn arrange(&mut self) {
        let (w, h) = self.size();
        let l = if self.settings { &mut self.rows } else { &mut self.msgs };
        l.lay_out(&self.ink, w - 2.0 * PAD);
        let v = self.view();
        let stick = self.stick && !self.settings;
        let l = if self.settings { &mut self.rows } else { &mut self.msgs };
        let most = (l.total - v.h).max(0.0);
        l.scroll = if stick { most } else { l.scroll.clamp(0.0, most) };
        unsafe {
            let r = self.box_rect(w, h);
            let to = [r.x + 14.0, r.y + 9.5, r.w - 24.0, r.h - 18.0].map(|v| self.px(v));
            if to != self.box_at { self.box_at = to; MoveWindow(self.edit, to[0], to[1], to[2], to[3], 1); }
            if self.settings == (IsWindowVisible(self.edit) != 0) { ShowWindow(self.edit, if self.settings { SW_HIDE } else { SW_SHOWNA }); }
        }
        self.place_field();
    }
    fn box_rect(&self, w: f32, h: f32) -> Rect { Rect::new(10.0, h - 10.0 - self.box_h, w - 64.0, self.box_h) }
    fn redraw(&self) { unsafe { InvalidateRect(self.win, null(), 0); } }
    /// Only this part changed.
    fn redraw_part(&self, r: Rect) {
        let r = RECT { left: (r.x * self.k) as i32, top: (r.y * self.k) as i32, right: ((r.x + r.w) * self.k).ceil() as i32, bottom: ((r.y + r.h) * self.k).ceil() as i32 };
        unsafe { InvalidateRect(self.win, &r, 0); }
    }

    fn tell(&self, m: Value) { self.line.send(&m.to_string(), &[]); }

    /// What changed on the page.
    pub fn show(&mut self, v: &Value) {
        if let Some(c) = v.get("colors") {
            let get = |k: &str| u32::from_str_radix(c[k].as_str().unwrap_or("#888888").trim_start_matches('#'), 16).map_or([136; 3], |n| [(n >> 16) as u8, (n >> 8) as u8, n as u8]);
            self.theme = ["bg", "fg", "dim", "line", "grid", "accent"].map(get);
            self.ink.recolor(&self.theme);
            self.dress();
            unsafe { InvalidateRect(self.edit, null(), 1); }
        }
        if let Some(h) = v.get("head") { self.head = h.clone(); }
        if let Some(b) = v.get("busy") { self.busy = b == true; }
        if let Some(h) = v.get("hint").and_then(Value::as_str) { self.hint = h.into(); unsafe { InvalidateRect(self.edit, null(), 1); } }
        if let Some(c) = v.get("commands").and_then(Value::as_array) { self.commands = c.iter().map(|c| [0, 1, 2].map(|i| c[i].as_str().unwrap_or("").to_string())).collect(); }
        if let Some(t) = v.get("input").and_then(Value::as_str) { self.write(t); }
        if v.get("down").is_some() { self.stick = true; }
        if let Some(m) = v.get("msgs") { self.msgs.take(m); if !self.settings { self.unpick_if_gone(); } }
        if let Some(r) = v.get("rows") { self.rows.take(r); if self.settings { self.unpick_if_gone(); } }
        if let Some(s) = v.get("settings") {
            let on = s == true;
            if on != self.settings {
                self.commit(false, false);
                (self.settings, self.picked, self.focus, self.pop) = (on, None, None, vec![]);
                self.rows.scroll = 0.0;
                if !on { self.rows = List { setting: true, ..List::default() }; }
                self.lay_out();
                if unsafe { GetForegroundWindow() } == self.win { unsafe { SetFocus(if on { self.win } else { self.edit }); } }
                return;
            }
        }
        let only_rows = v.as_object().is_some_and(|o| o.keys().all(|k| k == "msgs" || k == "rows" || k == "down"));
        let was = self.list().scroll;
        self.arrange();
        if only_rows {
            // a growing answer: what is above it stays as it is, unless everything moved up
            let (view, l, key) = (self.view(), self.list(), if self.settings { "rows" } else { "msgs" });
            let set: Vec<u64> = v[key]["set"].as_array().into_iter().flatten().filter_map(|n| n["i"].as_u64()).collect();
            let order = v[key]["order"].as_array().map_or(0, Vec::len);
            let first = l.order.iter().position(|i| set.contains(i)).unwrap_or(0);
            let same = l.scroll == was && self.rows_shown == order;
            let top = if same { l.tops.get(first).map_or(view.y, |t| (view.y + t - l.scroll - 3.0).max(view.y)) } else { view.y };
            self.redraw_part(Rect::new(0.0, top, view.w, (view.y + view.h - top).max(0.0)));
        } else { self.redraw(); }
        self.rows_shown = self.list().order.len();
        if uia::listening() { self.read_out(v); }
    }

    // ---- for screen readers (uia.rs)

    fn news(&self, n: News) { if uia::listening() { uia::queue(n); unsafe { PostMessageW(self.win, WM_NEWS, 0, 0); } } }

    /// New messages are read out when they are complete, and so is a setting that changed under the focus.
    fn read_out(&mut self, v: &Value) {
        if let (Some(p @ Part::Hit(row, _)), Some(r)) = (self.focused(), v.get("rows")) {
            if r["set"].as_array().is_some_and(|s| s.iter().any(|n| n["i"].as_u64() == Some(row))) { self.news(News::Changed(p)); }
        }
        let Some(last) = self.msgs.order.last().copied().filter(|_| !self.busy) else { return };
        // those that were there when the chat opened are not news, except the last
        let from = if self.read_to == 0 { self.msgs.order.len().saturating_sub(1) } else { self.msgs.order.iter().position(|i| *i > self.read_to).unwrap_or(self.msgs.order.len()) };
        let new: Vec<String> = self.msgs.order[from..].iter().filter_map(|i| self.msgs.nodes.get(i)).filter(|n| !rows::is_users(n)).map(|n| rows::said(n, false)).filter(|s| !s.is_empty()).collect();
        self.read_to = self.read_to.max(last);
        if !new.is_empty() { self.news(News::Say(new.join("\n"))); }
    }

    pub fn parts(&self) -> Vec<Part> {
        let own = |t: &(u64, Option<(usize, usize)>)| t.1.is_none().then_some(Part::Own(t.0));
        let (all, l) = (self.targets(), self.list());
        let mut out = vec![Part::Status];
        out.extend(all.iter().filter(|t| t.0 != SEND).filter_map(own));
        for id in &l.order {
            let (Some(n), Some(d)) = (l.nodes.get(id), l.drawn.get(id)) else { continue };
            if !rows::said(n, self.settings).is_empty() { out.push(Part::Row(*id)); }
            out.extend((0..d.hits.len()).map(|i| Part::Hit(*id, i)));
        }
        out.extend(all.iter().filter(|t| t.0 == SEND).filter_map(own));
        out
    }

    pub fn about(&self, p: Part) -> Option<About> {
        let ((w, h), l, v) = (self.size(), self.list(), self.view());
        let own = |id| self.head_rects(w).into_iter().find(|r| r.0 == id).map(|r| r.1);
        let place = |row: &u64| { let n = l.order.iter().position(|i| i == row)?; Some((l.nodes.get(row)?, l.drawn.get(row)?, v.y + l.tops.get(n)? - l.scroll)) };
        let (kind, name, r) = match p {
            Part::Status => (Kind::Text, format!("Chat. {}", self.head["status"].as_str().unwrap_or("")), Rect::new(PAD, 10.0, 90.0, 27.0)),
            Part::Own(MODEL) => (Kind::Choice(self.head["model"].as_str().unwrap_or("").into()), "AI model".into(), own(MODEL)?),
            Part::Own(SEND) => (Kind::Button, if self.busy { "Stop" } else { "Send" }.into(), self.send_rect(w, h)),
            Part::Own(id) => (Kind::Button, if id == CLOSE { "Close chat" } else if self.settings { "Back to the chat" } else { "Settings" }.into(), own(id)?),
            Part::Row(id) => {
                let (n, d, top) = place(&id)?;
                (if rows::is_heading(n) { Kind::Heading } else { Kind::Text }, rows::said(n, self.settings), Rect::new(PAD, top, w - 2.0 * PAD, d.h))
            }
            Part::Hit(id, i) => {
                let (n, d, top) = place(&id)?;
                let hit = d.hits.get(i)?;
                let (name, c) = rows::control(n, hit.id)?;
                let kind = match &hit.act {
                    Act::Click => rows::is_switch(c).map_or(Kind::Button, Kind::Switch),
                    Act::Pick(list, now) => Kind::Choice(list.iter().find(|o| o.0 == *now).map_or(now.clone(), |o| o.1.clone())),
                    Act::Color(now) => Kind::Color(now.clone()),
                    Act::Field { kind, value, .. } => Kind::Field { value: value.clone(), secret: kind == "password" },
                    Act::Range { min, max, step } => Kind::Range { now: value_in(n, hit.id).parse().unwrap_or(*min), min: *min, max: *max, step: *step },
                };
                (kind, name, Rect::new(hit.r.x + PAD, hit.r.y + top, hit.r.w, hit.r.h))
            }
        };
        let (at, k) = (self.on_screen(r.x, r.y), self.k as f64);
        let seen = matches!(p, Part::Status | Part::Own(_)) || r.y + r.h > v.y && r.y < v.y + v.h;
        Some(About { kind, name, on_screen: [at.x as f64, at.y as f64, r.w as f64 * k, r.h as f64 * k], seen })
    }

    /// What the keyboard is on, unless that is a text box: Windows knows those itself.
    pub fn focused(&self) -> Option<Part> {
        if unsafe { GetFocus() } != self.win { return None; }
        let (id, row) = *self.targets().get(self.focus?)?;
        Some(row.map_or(Part::Own(id), |(n, i)| Part::Hit(self.list().order[n], i)))
    }
    fn target(&self, p: Part) -> Option<(u64, Option<(usize, usize)>)> {
        match p {
            Part::Own(id) => Some((id, None)),
            Part::Hit(row, i) => { let l = self.list(); let n = l.order.iter().position(|r| *r == row)?; Some((l.drawn.get(&row)?.hits.get(i)?.id, Some((n, i)))) }
            _ => None,
        }
    }
    pub fn part_at(&self, x: i32, y: i32) -> Option<Part> {
        let mut p = POINT { x, y };
        unsafe { ScreenToClient(self.win, &mut p); }
        let (x, y) = (p.x as f32 / self.k, p.y as f32 / self.k);
        let l = self.list();
        if let Some((id, row)) = self.at(x, y) { return Some(row.map_or(Part::Own(id), |(n, i)| Part::Hit(l.order[n], i))); }
        let v = self.view();
        if !v.has(x, y) { return (y < HEAD).then_some(Part::Status); }
        l.seen(v).find(|(_, top, d)| y >= *top && y < top + d.h).map(|(n, ..)| Part::Row(l.order[n]))
    }
    pub fn press_later(&mut self, p: Part) { self.to_press = Some(p); unsafe { PostMessageW(self.win, WM_PRESS, 0, 0); } }
    fn press_now(&mut self) -> Then {
        let Some((id, row)) = self.to_press.take().and_then(|p| self.target(p)) else { return Then::Nothing };
        self.press(id, row, None)
    }
    /// Brings a row or a control into view.
    pub fn bring(&mut self, p: Part) {
        let (Part::Row(row) | Part::Hit(row, _)) = p else { return };
        let (v, l) = (self.view(), self.list());
        let Some((n, d)) = l.order.iter().position(|r| *r == row).and_then(|n| Some((n, l.drawn.get(&row)?))) else { return };
        let (y, h) = if let Part::Hit(_, i) = p { d.hits.get(i).map_or((0.0, d.h), |h| (h.r.y, h.r.h)) } else { (0.0, d.h) };
        let (top, end, s) = (l.tops[n] + y - 20.0, l.tops[n] + y + h + 20.0, l.scroll);
        self.scroll_by(if top < s { top - s } else if end > s + v.h { end - s - v.h } else { 0.0 });
    }
    pub fn go_to(&mut self, p: Part) {
        let Some(t) = self.target(p) else { return };
        if matches!(self.about(p).map(|a| a.kind), Some(Kind::Field { .. })) { return self.press_later(p); }
        self.focus = self.targets().iter().position(|x| *x == t);
        unsafe { SetFocus(self.win); }
        self.bring(p);
        self.news(News::Focus);
        self.redraw();
    }
    /// False when it cannot have that value.
    pub fn set(&mut self, p: Part, v: &str) -> bool {
        let Some((id, _)) = self.target(p) else { return false };
        let pick = |list: Vec<(String, String)>| list.into_iter().find(|o| o.1 == v || o.0 == v).map(|o| o.0);
        let v = match (p, self.about(p).map(|a| a.kind)) {
            (Part::Own(MODEL), _) => { return pick(self.head["models"].as_array().into_iter().flatten().filter_map(Value::as_str).map(|m| (m.into(), m.into())).collect()).map(|v| self.tell(json!({ "e": "model", "v": v }))).is_some(); }
            (Part::Hit(row, i), Some(Kind::Choice(_))) => match self.list().drawn.get(&row).and_then(|d| d.hits.get(i)).map(|h| &h.act) { Some(Act::Pick(list, _)) => pick(list.clone()), _ => None },
            (_, Some(Kind::Range { step, .. })) => v.parse().ok().map(|n| number(n, step)),
            (_, Some(Kind::Color(_))) => Some(v.to_lowercase()).filter(|c| c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit())),
            (_, Some(Kind::Field { .. })) => Some(v.into()),
            _ => None,
        };
        v.map(|v| self.tell(json!({ "e": "change", "i": id, "v": v }))).is_some()
    }

    fn unpick_if_gone(&mut self) { let n = self.list().order.len(); if self.picked.is_some_and(|(a, b)| a.0.max(b.0) >= n) { self.picked = None; } }

    // ---- the message box

    fn write(&mut self, s: &str) {
        unsafe {
            SetWindowTextW(self.edit, boxed(s).as_ptr());
            let n = GetWindowTextLengthW(self.edit) as usize;
            SendMessageW(self.edit, EM_SETSEL, n, n as isize);
        }
        self.typed();
    }
    /// The text changed: a new height, and the commands that fit it.
    fn typed(&mut self) {
        let lines = unsafe { SendMessageW(self.edit, EM_GETLINECOUNT, 0, 0) } as f32;
        self.box_h = (lines * self.line_h() + 19.0).clamp(38.0, 160.0);
        self.pop = rows::matches(&self.commands, &text_in(self.edit));
        (self.pop_at, self.pop_top) = (0, 0);
        self.lay_out();
        self.read_command();
    }
    fn read_command(&mut self) {
        let now = self.pop.get(self.pop_at).copied();
        if now == std::mem::replace(&mut self.read_cmd, now) { return; }
        if let Some(c) = now.map(|i| &self.commands[i]) { self.news(News::Say(format!("/{}, {}", c[0], c[2]))); }
    }
    fn line_h(&self) -> f32 {
        unsafe {
            let dc = GetDC(self.edit);
            let old = SelectObject(dc, self.font);
            let mut m: TEXTMETRICW = zeroed();
            GetTextMetricsW(dc, &mut m);
            SelectObject(dc, old);
            ReleaseDC(self.edit, dc);
            m.tmHeight as f32 / self.k
        }
    }
    fn send(&mut self) {
        let text = text_in(self.edit).trim().to_string();
        if text.is_empty() { return; }
        self.tell(json!({ "e": "send", "v": text }));
        if self.sent.last() != Some(&text) { self.sent.push(text); if self.sent.len() > 50 { self.sent.remove(0); } }
        self.walk = None;
        self.stick = true;
        self.write("");
    }
    /// Takes a command from the list. It is sent at once when it needs nothing more.
    fn fill(&mut self, i: usize, submit: bool) {
        let Some(c) = self.pop.get(i).map(|n| &self.commands[*n]) else { return };
        let more = !c[1].is_empty();
        let text = format!("/{}{}", c[0], if more { " " } else { "" });
        self.write(&text);
        self.pop.clear();
        if submit && !more { self.send(); }
        self.redraw();
    }
    fn move_pop(&mut self, to: usize) {
        self.pop_at = to;
        let fit = self.pop_fit();
        self.pop_top = self.pop_top.clamp((to + 1).saturating_sub(fit), to);
        self.read_command();
        self.redraw();
    }
    fn pop_fit(&self) -> usize { self.pop.len().min(7) }
    fn pop_rect(&self) -> Rect { let (w, h) = self.size(); let ph = self.pop_fit() as f32 * POP_ROW + 10.0; Rect::new(10.0, h - self.box_h - 17.0 - ph, w - 20.0, ph) }

    /// A key in the message box. True: taken care of.
    fn key(&mut self, k: VIRTUAL_KEY) -> bool {
        let (shift, ctrl) = (down(VK_SHIFT), down(VK_CONTROL));
        if ctrl && k == b'C' as u16 {
            let (mut a, mut b) = (0u32, 0u32);
            unsafe { SendMessageW(self.edit, EM_GETSEL, &mut a as *mut u32 as usize, &mut b as *mut u32 as isize); }
            return a == b && self.copy_picked();
        }
        if !self.pop.is_empty() {
            let n = self.pop.len();
            match k {
                VK_DOWN => { self.move_pop((self.pop_at + 1) % n); return true; }
                VK_UP => { self.move_pop((self.pop_at + n - 1) % n); return true; }
                VK_ESCAPE => { self.pop.clear(); self.redraw(); return true; }
                VK_TAB => { self.fill(self.pop_at, false); return true; }
                VK_RETURN if !shift && text_in(self.edit) != format!("/{}", self.commands[self.pop[self.pop_at]][0]) => { self.fill(self.pop_at, true); return true; }
                _ => {}
            }
        } else if (k == VK_UP || k == VK_DOWN) && !shift && !self.sent.is_empty() {
            // back through what was sent, like a terminal
            let now = text_in(self.edit);
            if now.is_empty() || self.walk.is_some_and(|i| self.sent.get(i) == Some(&now)) {
                let to = match (self.walk, k) { (None, VK_UP) => Some(self.sent.len() - 1), (Some(i), VK_UP) => Some(i.saturating_sub(1)), (Some(i), _) if i + 1 < self.sent.len() => Some(i + 1), (None, _) => return false, _ => None };
                self.walk = to;
                let text = to.map_or(String::new(), |i| self.sent[i].clone());
                self.write(&text);
                self.pop.clear();
                return true;
            }
        }
        match k {
            VK_RETURN if !shift => self.send(),
            VK_ESCAPE => self.tell(json!({ "e": "esc" })),
            VK_TAB => self.tab(shift),
            VK_PRIOR => self.scroll_by(-self.view().h * 0.9),
            VK_NEXT => self.scroll_by(self.view().h * 0.9),
            _ => return false,
        }
        true
    }

    // ---- the keyboard outside a text box

    /// Everything that can be clicked, top to bottom. `row`: only those in the list have one.
    fn targets(&self) -> Vec<(u64, Option<(usize, usize)>)> {
        let mut t = vec![];
        if self.head["models"].as_array().is_some_and(|m| !m.is_empty()) { t.push((MODEL, None)); }
        t.extend([(GEAR, None), (CLOSE, None)]);
        let l = self.list();
        for (n, id) in l.order.iter().enumerate() { if let Some(d) = l.drawn.get(id) { t.extend(d.hits.iter().enumerate().map(|(i, h)| (h.id, Some((n, i))))); } }
        if !self.settings { t.push((SEND, None)); }
        t
    }
    fn tab(&mut self, back: bool) {
        let all = self.targets();
        let next = match (self.focus, back) { (None, false) => Some(0), (None, true) => Some(all.len() - 1), (Some(i), false) => Some(i + 1).filter(|i| *i < all.len()), (Some(i), true) => i.checked_sub(1) };
        // past the ends: back to the message box, or around the settings
        self.focus = next.or(self.settings.then_some(if back { all.len() - 1 } else { 0 }));
        unsafe { SetFocus(if self.focus.is_none() { self.edit } else { self.win }); }
        if let Some(p) = self.focused() { self.bring(p); self.news(News::Focus); }
        self.redraw();
    }
    fn key_outside(&mut self, k: VIRTUAL_KEY) -> Then {
        let (shift, ctrl, page) = (down(VK_SHIFT), down(VK_CONTROL), self.view().h * 0.9);
        let at = self.focus.and_then(|f| self.targets().get(f).copied());
        match k {
            VK_TAB => self.tab(shift),
            VK_ESCAPE => self.tell(json!({ "e": "esc" })),
            VK_RETURN | VK_SPACE => if let Some((id, row)) = at { return self.press(id, row, None); },
            VK_LEFT | VK_RIGHT => if let Some((id, Some((n, i)))) = at { self.nudge(id, n, i, k == VK_RIGHT); },
            VK_UP => self.scroll_by(-50.0),
            VK_DOWN => self.scroll_by(50.0),
            VK_PRIOR => self.scroll_by(-page),
            VK_NEXT => self.scroll_by(page),
            VK_HOME => self.scroll_by(-1e9),
            VK_END => self.scroll_by(1e9),
            _ if ctrl && k == b'C' as u16 => { self.copy_picked(); }
            _ => {}
        }
        Then::Nothing
    }
    /// Left and right on a slider or a list of choices.
    fn nudge(&mut self, id: u64, n: usize, i: usize, more: bool) {
        let l = self.list();
        let Some(d) = l.drawn.get(&l.order[n]) else { return };
        let v = match &d.hits[i].act {
            Act::Range { min, max, step } => {
                let now = value_in(&l.nodes[&l.order[n]], id).parse::<f64>().unwrap_or(*min);
                number((now + if more { *step } else { -*step }).clamp(*min, *max), *step)
            }
            Act::Pick(list, now) => {
                let at = list.iter().position(|o| o.0 == *now).unwrap_or(0);
                let Some(o) = list.get(if more { at + 1 } else { at.wrapping_sub(1) }) else { return };
                o.0.clone()
            }
            _ => return,
        };
        self.tell(json!({ "e": "change", "i": id, "v": v }));
    }

    // ---- the mouse

    /// What is at a point: its id, and its place in the list.
    fn at(&self, x: f32, y: f32) -> Option<(u64, Option<(usize, usize)>)> {
        let (w, h) = self.size();
        if y < HEAD { return self.head_rects(w).into_iter().find(|r| r.1.has(x, y)).map(|r| (r.0, None)); }
        if !self.settings && self.send_rect(w, h).has(x, y) { return Some((SEND, None)); }
        let v = self.view();
        if !v.has(x, y) { return None; }
        self.list().seen(v).find_map(|(n, top, d)| d.hits.iter().position(|t| t.r.has(x - PAD, y - top)).map(|i| (d.hits[i].id, Some((n, i)))))
    }
    fn send_rect(&self, w: f32, h: f32) -> Rect { Rect::new(w - 46.0, h - 46.0, 36.0, 36.0) }
    fn head_rects(&self, w: f32) -> Vec<(u64, Rect)> {
        let mut r = vec![(GEAR, Rect::new(w - 74.0, 10.0, 38.0, 27.0)), (CLOSE, Rect::new(w - 34.0, 10.0, 24.0, 27.0))];
        if let Some((x, wide)) = self.model_place(w) { r.push((MODEL, Rect::new(x, 12.5, wide, 22.0))); }
        r
    }
    /// The model list goes between the status and SET, as wide as there is room for.
    fn model_place(&self, w: f32) -> Option<(f32, f32)> {
        if !self.head["models"].as_array().is_some_and(|m| !m.is_empty()) { return None; }
        let status = self.label(self.head["status"].as_str().unwrap_or(""), 1.4).map_or(0.0, |t| t.w);
        let x = (105.0 + status + 9.0).min(w - 160.0);
        Some((x, w - 82.0 - x))
    }
    fn label(&self, s: &str, spacing: f32) -> Option<Text> { self.ink.text(&[(&s.to_uppercase(), Run::Plain)], Style { size: 10.0, tall: 1.4, spacing, one_line: true, ..PLAIN }, 1000.0).ok() }

    /// The letter nearest to a point, for selecting text.
    fn spot(&self, x: f32, y: f32, exact: bool) -> Option<Spot> {
        let v = self.view();
        let mut best: Option<(f32, Spot)> = None;
        for (n, top, d) in self.list().seen(v) {
            for (i, item) in d.items.iter().enumerate() {
                let Item::Text { x: tx, y: ty, t, pick: true, .. } = item else { continue };
                let (lx, ly) = (x - PAD - tx, y - top - ty);
                let inside = lx >= -4.0 && lx <= t.w + 4.0 && ly >= 0.0 && ly <= t.h;
                if exact && !inside { continue; }
                let far = if ly < 0.0 { -ly } else { (ly - t.h).max(0.0) };
                if best.as_ref().is_none_or(|b| far < b.0) { best = Some((far, (n, i, if ly < 0.0 { 0 } else if ly > t.h { t.chars.len() as u32 } else { t.spot(lx, ly) }))); }
            }
        }
        best.map(|b| b.1)
    }

    fn mouse_down(&mut self, x: f32, y: f32, twice: bool) -> Then {
        self.commit(true, false);
        self.focus = None;
        let (w, _) = self.size();
        if let Some((dx, dy)) = self.edge(x, y) {
            let (from, (w, h)) = (self.on_screen(x, y), self.size());
            self.start(Drag::Size { from, w, h, dx, dy });
            return Then::Nothing;
        }
        if !self.pop.is_empty() && self.pop_rect().has(x, y) {
            self.fill(self.pop_top + ((y - self.pop_rect().y - 5.0) / POP_ROW).max(0.0) as usize, true);
            return Then::Nothing;
        }
        if let Some((id, row)) = self.at(x, y) { return self.press(id, row, Some(x)); }
        if let Some(bar) = self.bar().filter(|b| x > w - 12.0 && self.view().has(x, y) && b.h > 0.0) {
            self.start(Drag::Bar(if bar.has(bar.x, y) { y - bar.y } else { bar.h / 2.0 }));
            self.mouse_move(x, y);
            return Then::Nothing;
        }
        let had = self.picked.take().is_some();
        if let Some(s) = self.spot(x, y, true) {
            if twice { self.picked = Some(self.word(s)); } else { self.picked = Some((s, s)); self.start(Drag::Text); }
            self.redraw();
        } else if had { self.redraw(); }
        Then::Nothing
    }
    fn on_screen(&self, x: f32, y: f32) -> POINT { let mut p = POINT { x: self.px(x), y: self.px(y) }; unsafe { ClientToScreen(self.win, &mut p); } p }
    fn start(&mut self, d: Drag) { self.drag = Some(d); unsafe { SetCapture(self.win); } }
    fn word(&self, s: Spot) -> (Spot, Spot) {
        let l = self.list();
        let Some(Item::Text { t, .. }) = l.drawn.get(&l.order[s.0]).and_then(|d| d.items.get(s.1)) else { return (s, s) };
        let letter = |i: usize| t.chars.get(i).is_some_and(|c| char::from_u32(*c as u32).is_none_or(|c| c.is_alphanumeric() || c == '_'));
        let (mut a, mut b) = (s.2 as usize, s.2 as usize);
        while a > 0 && letter(a - 1) { a -= 1; }
        while letter(b) { b += 1; }
        ((s.0, s.1, a as u32), (s.0, s.1, b as u32))
    }

    /// A click, or Enter on what the Tab key reached (then `x` is None).
    fn press(&mut self, id: u64, row: Option<(usize, usize)>, x: Option<f32>) -> Then {
        let (w, _) = self.size();
        let Some((n, i)) = row else {
            match id {
                GEAR => self.tell(json!({ "e": "gear" })),
                CLOSE => self.tell(json!({ "e": "close" })),
                SEND => if self.busy { self.tell(json!({ "e": "stop" })) } else { self.send() },
                _ => {
                    let list = self.head["models"].as_array().into_iter().flatten().filter_map(Value::as_str).map(|m| (m.to_string(), m.to_string())).collect();
                    let at = self.head_rects(w).into_iter().find(|r| r.0 == MODEL).map_or(Rect::new(0.0, 0.0, 0.0, 0.0), |r| r.1);
                    return Then::Menu { id, at, list, now: self.head["model"].as_str().unwrap_or("").into() };
                }
            }
            return Then::Nothing;
        };
        let v = self.view();
        let l = self.list();
        let Some(h) = l.drawn.get(&l.order[n]).and_then(|d| d.hits.get(i)) else { return Then::Nothing };
        let r = Rect::new(h.r.x + PAD, h.r.y + v.y + l.tops[n] - l.scroll, h.r.w, h.r.h);
        match &h.act {
            Act::Click => self.tell(json!({ "e": "click", "i": id })),
            Act::Pick(list, now) => return Then::Menu { id, at: r, list: list.clone(), now: now.clone() },
            Act::Color(now) => return Then::Color { id, now: now.clone() },
            Act::Field { value, list, .. } if !list.is_empty() && x.is_some_and(|x| x > r.x + r.w - 28.0) => {
                // the suggestions of a text field
                let all: Vec<(String, String)> = l.nodes.values().flat_map(|n| std::iter::once(n).chain(n["k"].as_array().into_iter().flatten())).filter(|n| n["id"].as_str() == Some(list))
                    .flat_map(|n| n["o"].as_array().into_iter().flatten()).map(|o| (o[0].as_str().unwrap_or("").to_string(), o[0].as_str().unwrap_or("").to_string())).collect();
                if !all.is_empty() { return Then::Menu { id, at: r, list: all, now: value.clone() }; }
                self.edit_field((n, i));
            }
            Act::Field { .. } => self.edit_field((n, i)),
            Act::Range { min, max, step } => if let Some(x) = x {
                let d = Drag::Slide { id, r, min: *min, max: *max, step: *step, sent: String::new() };
                self.start(d);
                self.mouse_move(x, r.y);
            },
        }
        Then::Nothing
    }

    fn mouse_move(&mut self, x: f32, y: f32) {
        let (v, line, c) = (self.view(), self.line.clone(), self.on_screen(x, y));
        match &mut self.drag {
            Some(Drag::Text) => {
                if y < v.y { self.scroll_by(-12.0); } else if y > v.y + v.h { self.scroll_by(12.0); }
                if let (Some(s), Some(p)) = (self.spot(x, y, false), &mut self.picked) { if p.1 != s { p.1 = s; self.redraw(); } }
            }
            Some(Drag::Bar(grab)) => {
                let grab = *grab;
                let (Some(b), l) = (self.bar(), self.list()) else { return };
                let to = (y - grab - v.y) / (v.h - b.h).max(1.0) * (l.total - v.h);
                let by = to - l.scroll;
                self.scroll_by(by);
            }
            Some(Drag::Slide { id, r, min, max, step, sent }) => {
                let part = ((x - r.x - 6.5) / (r.w - 13.0)).clamp(0.0, 1.0) as f64;
                let s = number(*min + ((*max - *min) * part / *step).round() * *step, *step);
                if *sent != s { line.send(&json!({ "e": "input", "i": *id, "v": s }).to_string(), &[]); *sent = s; }
            }
            Some(Drag::Size { from, w, h, dx, dy }) => {
                // it stands on the pet's middle, so both sides move
                self.w = (*w + *dx * 2.0 * (c.x - from.x) as f32 / self.k).clamp(308.0, 1100.0);
                self.h = (*h + *dy * (from.y - c.y) as f32 / self.k).max(300.0);
                let a = self.at;
                self.place(a.0, a.1, a.2);
            }
            None => {
                let hot = self.at(x, y).map_or(0, |t| t.0);
                if hot != self.hot { self.hot = hot; self.redraw(); }
                let shape = if let Some((dx, dy)) = self.edge(x, y) { if dx == 0.0 { IDC_SIZENS } else if dy == 0.0 { IDC_SIZEWE } else if dx > 0.0 { IDC_SIZENESW } else { IDC_SIZENWSE } }
                    else if hot != 0 || !self.pop.is_empty() && self.pop_rect().has(x, y) { IDC_HAND }
                    else if self.spot(x, y, true).is_some() { IDC_IBEAM } else { IDC_ARROW };
                unsafe { SetCursor(LoadCursorW(null_mut(), shape)); }
            }
        }
    }
    fn mouse_up(&mut self) {
        match self.drag.take() {
            Some(Drag::Slide { id, sent, .. }) => self.tell(json!({ "e": "change", "i": id, "v": sent })),
            Some(Drag::Size { .. }) => self.tell(json!({ "e": "size", "w": (self.w + 12.0).round(), "h": (self.h + self.at.2).round() })),
            Some(Drag::Text) => if self.picked.is_some_and(|p| p.0 == p.1) { self.picked = None; },
            None => return,
            _ => {}
        }
        unsafe { ReleaseCapture(); }
    }
    /// The edges that change the size: top, and both sides. Which way each grows it.
    fn edge(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        let (w, _) = self.size();
        let (dx, dy) = (if x < 5.0 { -1.0 } else if x > w - 5.0 { 1.0 } else { 0.0 }, if y < 6.0 { 1.0 } else { 0.0 });
        (dx != 0.0 || dy != 0.0).then_some((dx, dy))
    }
    fn wheel(&mut self, x: f32, y: f32, turn: f32) {
        if !self.pop.is_empty() && self.pop_rect().has(x, y) {
            self.pop_top = (self.pop_top as f32 - turn.signum()).clamp(0.0, (self.pop.len() - self.pop_fit()) as f32) as usize;
            return self.redraw();
        }
        let (w, h) = self.size();
        if !self.settings && self.box_h >= 160.0 && self.box_rect(w, h).has(x, y) { unsafe { SendMessageW(self.edit, EM_LINESCROLL, 0, -turn.signum() as isize * 3); } return; }
        self.scroll_by(-turn * 100.0);
    }
    fn scroll_by(&mut self, by: f32) {
        let v = self.view();
        let l = if self.settings { &mut self.rows } else { &mut self.msgs };
        let most = (l.total - v.h).max(0.0);
        l.scroll = (l.scroll + by).clamp(0.0, most);
        if !self.settings { self.stick = self.msgs.scroll >= most - 2.0; }
        self.place_field();
        self.redraw();
    }
    fn bar(&self) -> Option<Rect> {
        let (v, l) = (self.view(), self.list());
        if l.total <= v.h + 1.0 { return None; }
        let h = (v.h * v.h / l.total).max(24.0);
        Some(Rect::new(v.w - 6.0, v.y + (v.h - h) * l.scroll / (l.total - v.h), 4.0, h))
    }

    fn copy_picked(&self) -> bool {
        let Some((a, b)) = self.picked.map(|(a, b)| (a.min(b), a.max(b))) else { return false };
        let l = self.list();
        let mut out: Vec<String> = vec![];
        for n in a.0..=b.0 {
            let Some(d) = l.order.get(n).and_then(|id| l.drawn.get(id)) else { continue };
            for (i, item) in d.items.iter().enumerate() {
                let Item::Text { t, pick: true, .. } = item else { continue };
                if (n, i) < (a.0, a.1) || (n, i) > (b.0, b.1) { continue; }
                out.push(t.part(if (n, i) == (a.0, a.1) { a.2 } else { 0 }, if (n, i) == (b.0, b.1) { b.2 } else { u32::MAX }));
            }
        }
        copy(self.win, &out.join("\n"));
        true
    }

    // ---- typing into a setting

    fn edit_field(&mut self, at: (usize, usize)) {
        let l = self.list();
        let Some(Act::Field { kind, value, .. }) = l.drawn.get(&l.order[at.0]).and_then(|d| d.hits.get(at.1)).map(|h| &h.act) else { return };
        let area = kind == "area";
        let style = (if area { ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN } else { ES_AUTOHSCROLL }) | if kind == "password" { ES_PASSWORD } else { 0 };
        let about = self.about(Part::Hit(l.order[at.0], at.1));
        let name = self.named(&about.map_or(String::new(), |a| a.name));
        let win = self.text_box(style as u32, self.font);
        unsafe {
            SetWindowTextW(win, boxed(value).as_ptr());
            if !area { SendMessageW(win, EM_SETSEL, 0, -1); }
            self.field = Some(Field { at, win, name, area });
            self.place_field();
            ShowWindow(win, SW_SHOWNA);
            SetFocus(win);
        }
    }
    fn place_field(&self) {
        let Some(f) = &self.field else { return };
        let (v, l) = (self.view(), &self.rows);
        let Some(h) = l.order.get(f.at.0).and_then(|id| l.drawn.get(id)).and_then(|d| d.hits.get(f.at.1)) else { return };
        let (y, line) = (v.y + l.tops[f.at.0] + h.r.y - l.scroll, self.line_h());
        let (y, tall) = if f.area { (y + 8.0, h.r.h - 16.0) } else { (y + (h.r.h - line) / 2.0, line) };
        // never over the header
        let cut = (v.y - y).clamp(0.0, tall);
        unsafe { MoveWindow(f.win, self.px(h.r.x + PAD + 11.0), self.px(y + cut), self.px(h.r.w - 22.0), self.px(tall - cut), 1); }
    }
    /// Done typing. `keep`: the new text counts. `enter`: Enter was pressed, which starts a search.
    fn commit(&mut self, keep: bool, enter: bool) {
        let Some(f) = self.field.take() else { return };
        let text = text_in(f.win);
        unsafe { if GetFocus() == f.win { SetFocus(self.win); } DestroyWindow(f.win); DestroyWindow(f.name); }
        // the page may have made its rows again meanwhile, so ask the list who is there now
        let l = &self.rows;
        let Some(h) = l.order.get(f.at.0).and_then(|id| l.drawn.get(id)).and_then(|d| d.hits.get(f.at.1)) else { return };
        if let Act::Field { value, .. } = &h.act { if keep && (enter || *value != text) { self.tell(json!({ "e": if enter { "enter" } else { "change" }, "i": h.id, "v": text })); } }
        self.redraw();
    }

    // ---- drawing

    /// `part`: what has to be drawn again, in screen pixels. The rest is still in the ink.
    fn paint(&mut self, dc: HDC, part: &RECT) {
        let (w, h) = self.size();
        let mut wait = false;
        let again = Rect::new(part.left as f32 / self.k, part.top as f32 / self.k, (part.right - part.left) as f32 / self.k, (part.bottom - part.top) as f32 / self.k);
        let v = self.view();
        self.ink.begin();
        self.ink.clip(again);
        self.ink.plate(Rect::new(0.0, 0.0, w, h), 0.0, Some(C::Bg), None, false);
        self.ink.clip(v);
        if !self.settings { self.ink.paper(v); }
        {
            let (ink, l) = (&self.ink, self.list());
            let picked = self.picked.map(|(a, b)| (a.min(b), a.max(b)));
            let ring = self.focus.and_then(|f| self.targets().get(f).copied());
            for (n, top, d) in l.seen(v) {
                wait |= d.items.iter().any(|i| matches!(i, Item::Waiting { .. }));
                if top > again.y + again.h || top + d.h + 4.0 < again.y { continue; }
                for (i, item) in d.items.iter().enumerate() {
                    let sel = picked.filter(|(a, b)| (n, i) >= (a.0, a.1) && (n, i) <= (b.0, b.1)).map(|(a, b)| (if (n, i) == (a.0, a.1) { a.2 } else { 0 }, if (n, i) == (b.0, b.1) { b.2 } else { u32::MAX }));
                    self.item(item, top, sel);
                }
                if let Some((_, Some((_, i)))) = ring.filter(|r| r.1.is_some_and(|r| r.0 == n)) {
                    if let Some(h) = d.hits.get(i) { ink.plate(Rect::new(h.r.x + PAD - 2.0, h.r.y + top - 2.0, h.r.w + 4.0, h.r.h + 4.0), 8.0, None, Some(C::Accent), false); }
                }
            }
            if let Some(b) = self.bar() { ink.plate(b, 2.0, Some(C::Line), None, false); }
            ink.unclip();
            if again.y < HEAD { self.paint_head(w); }
            if !self.settings && again.y + again.h > v.y + v.h - if self.pop.is_empty() { 0.0 } else { self.pop_rect().h } { self.paint_box(w, h); }
            if let Some((id, None)) = ring {
                let r = if id == SEND { self.send_rect(w, h) } else { self.head_rects(w).into_iter().find(|r| r.0 == id).map_or(Rect::new(0.0, 0.0, 0.0, 0.0), |r| r.1) };
                ink.plate(Rect::new(r.x - 2.0, r.y - 2.0, r.w + 4.0, r.h + 4.0), 12.0, None, Some(C::Accent), false);
            }
        }
        self.ink.unclip();
        if self.ink.end().is_err() { self.fresh_ink(self.px(w), self.px(h)); self.lay_out(); return; }
        self.ink.show(dc, part.left, part.top, part.right - part.left, part.bottom - part.top);
        unsafe { if wait { SetTimer(self.win, 1, 500, None); } else { KillTimer(self.win, 1); } }
    }

    fn item(&self, item: &Item, top: f32, picked: Option<(u32, u32)>) {
        let ink = &self.ink;
        let at = |r: &Rect| Rect::new(r.x + PAD, r.y + top, r.w, r.h);
        match item {
            Item::Speech { r, user } => ink.speech(at(r), if *user { C::Fg } else { C::Bg }, if *user { C::Fg } else { C::Line }, *user),
            Item::Plate { r, round, fill, line, dashed } => ink.plate(at(r), *round, *fill, *line, *dashed),
            Item::Text { x, y, t, c, .. } => ink.put(t, x + PAD, y + top, *c, picked),
            Item::Dot { x, y, r, c } => ink.dot(x + PAD, y + top, *r, *c, false),
            Item::Swatch { r, c } => ink.dot_rgb(at(r), *c),
            Item::Line { a, b, c, wide } => ink.line(a.0 + PAD, a.1 + top, b.0 + PAD, b.1 + top, *c, *wide),
            Item::Waiting { x, y } => ink.dot(x + PAD, y + top, 4.0, if self.blink { C::Line } else { C::Accent }, false),
        }
    }

    fn paint_head(&self, w: f32) {
        let ink = &self.ink;
        let word = |s: &str, x: f32, c: C| { if let Some(t) = self.label(s, 1.4) { ink.put(&t, x, 16.5, c, None); } };
        word("01 / Chat", PAD, C::Fg);
        let (dot, model) = (self.head["dot"].as_str().unwrap_or(""), self.model_place(w));
        ink.dot(93.0, 23.5, 3.5, if dot == "on" { C::Fg } else { C::Accent }, dot == "warn");
        let room = model.map_or(w - 82.0, |m| m.0) - 114.0;
        if let Ok(t) = ink.text(&[(&self.head["status"].as_str().unwrap_or("").to_uppercase(), Run::Plain)], Style { size: 10.0, tall: 1.4, spacing: 1.4, one_line: true, ..PLAIN }, room) { ink.put(&t, 105.0, 16.5, C::Dim, None); }
        if let Some((x, wide)) = model {
            ink.plate(Rect::new(x, 12.5, wide, 22.0), 11.0, None, Some(if self.hot == MODEL { C::Fg } else { C::Line }), false);
            if let Ok(t) = ink.text(&[(self.head["model"].as_str().unwrap_or(""), Run::Plain)], Style { size: 10.0, tall: 1.4, one_line: true, ..PLAIN }, wide - 34.0) { ink.put(&t, x + 12.0, 16.5, C::Fg, None); }
            let (ax, ay) = (x + wide - 13.0, 23.5);
            ink.line(ax - 4.0, ay - 2.0, ax, ay + 2.0, C::Fg, 1.4);
            ink.line(ax, ay + 2.0, ax + 4.0, ay - 2.0, C::Fg, 1.4);
        }
        word("Set", w - 68.0, if self.settings || self.hot == GEAR { C::Fg } else { C::Dim });
        let c = if self.hot == CLOSE { C::Fg } else { C::Dim };
        ink.line(w - 26.0, 19.5, w - 18.0, 27.5, c, 1.5);
        ink.line(w - 18.0, 19.5, w - 26.0, 27.5, c, 1.5);
        ink.line(0.0, HEAD - 0.5, w, HEAD - 0.5, C::Line, 1.0);
    }

    fn paint_box(&self, w: f32, h: f32) {
        let ink = &self.ink;
        let top = h - self.box_h - 20.5;
        ink.line(0.0, top, w, top, C::Line, 1.0);
        ink.plate(self.box_rect(w, h), 18.0, None, Some(if unsafe { GetFocus() } == self.edit { C::Fg } else { C::Line }), false);
        let r = self.send_rect(w, h);
        let (cx, cy) = (r.x + 18.0, r.y + 18.0);
        ink.dot(cx, cy, 18.0, if self.hot == SEND { C::Accent } else { C::Fg }, false);
        if self.busy { ink.plate(Rect::new(cx - 4.5, cy - 4.5, 9.0, 9.0), 1.0, Some(C::Bg), None, false); }
        else { for (x0, y0, x1, y1) in [(0.0, 5.5, 0.0, -5.0), (-4.0, -1.0, 0.0, -5.5), (4.0, -1.0, 0.0, -5.5)] { ink.line(cx + x0, cy + y0, cx + x1, cy + y1, C::Bg, 1.4); } }
        if self.pop.is_empty() { return; }
        let p = self.pop_rect();
        ink.plate(p, 12.0, Some(C::Bg), Some(C::Line), false);
        for (row, i) in (self.pop_top..self.pop.len()).take(self.pop_fit()).enumerate() {
            let (c, y, on) = (&self.commands[self.pop[i]], p.y + 5.0 + row as f32 * POP_ROW, i == self.pop_at);
            if on { ink.plate(Rect::new(p.x + 5.0, y, p.w - 10.0, POP_ROW), 8.0, Some(C::Fg), None, false); }
            let one = |s: &str, size, width| ink.text(&[(s, Run::Plain)], Style { size, tall: 1.3, one_line: true, ..PLAIN }, width).ok();
            let Some(name) = one(&format!("/{}", c[0]), 12.0, p.w) else { continue };
            ink.put(&name, p.x + 13.0, y + 4.0, if on { C::Bg } else { C::Fg }, None);
            let x = p.x + 23.0 + name.w;
            if let Some(t) = one(&c[2], 11.0, p.x + p.w - 13.0 - x) { ink.put(&t, x, y + 5.0, if on { C::Bg } else { C::Dim }, None); }
        }
    }
}

/// The value of the control `id` somewhere in a row.
fn value_in(n: &Value, id: u64) -> String {
    if n["i"].as_u64() == Some(id) { return match &n["v"] { Value::String(s) => s.clone(), v => v.to_string() }; }
    n["k"].as_array().into_iter().flatten().map(|k| value_in(k, id)).find(|v| !v.is_empty()).unwrap_or_default()
}
/// A number as the page writes it: no more decimals than the step has.
fn number(v: f64, step: f64) -> String {
    let decimals = (0..6).find(|d| { let s = step * 10f64.powi(*d); (s - s.round()).abs() < 1e-6 }).unwrap_or(6) as usize;
    format!("{v:.decimals$}")
}

/// Shows a list of choices under `at`, or the color picker, and tells the page what was picked.
fn ask(win: HWND, then: Then) {
    let (id, v) = match then {
        Then::Nothing => return,
        Then::Menu { id, at, list, now } => unsafe {
            let k = with(|c| c.k).unwrap_or(1.0);
            let mut p = POINT { x: (at.x * k) as i32, y: ((at.y + at.h + 2.0) * k) as i32 };
            ClientToScreen(win, &mut p);
            let m = CreatePopupMenu();
            for (i, (value, text)) in list.iter().enumerate() {
                AppendMenuW(m, MF_STRING | if *value == now { MF_CHECKED } else { 0 }, i + 1, wide(&text.replace('&', "&&")).as_ptr());
            }
            ASKING.set(true);
            let pick = TrackPopupMenu(m, TPM_RETURNCMD | TPM_NONOTIFY, p.x, p.y, 0, win, null()) as usize;
            ASKING.set(false);
            DestroyMenu(m);
            let Some(o) = pick.checked_sub(1).and_then(|i| list.get(i)) else { return };
            (id, o.0.clone())
        },
        Then::Color { id, now } => unsafe {
            let n = u32::from_str_radix(now.trim_start_matches('#'), 16).unwrap_or(0);
            let mut own = [0x00ff_ffff; 16];
            let mut c: CHOOSECOLORW = zeroed();
            c.lStructSize = size_of::<CHOOSECOLORW>() as u32;
            c.hwndOwner = win;
            c.rgbResult = (n & 0xff) << 16 | n & 0xff00 | n >> 16;
            c.lpCustColors = own.as_mut_ptr();
            c.Flags = CC_RGBINIT | CC_FULLOPEN;
            ASKING.set(true);
            let ok = ChooseColorW(&mut c);
            ASKING.set(false);
            if ok == 0 { return; }
            let r = c.rgbResult;
            (id, format!("#{:06x}", (r & 0xff) << 16 | r & 0xff00 | r >> 16 & 0xff))
        },
    };
    with(|c| c.tell(if id == MODEL { json!({ "e": "model", "v": v }) } else { json!({ "e": "change", "i": id, "v": v }) }));
}

unsafe extern "system" fn on_message(win: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_CTLCOLOREDIT {
        let b = BOX.get();
        SetBkColor(w as HDC, b.0);
        SetTextColor(w as HDC, b.1);
        return b.2 as LRESULT;
    }
    if win != with(|c| c.win).unwrap_or(null_mut()) { return DefWindowProcW(win, msg, w, l); }
    let k = with(|c| c.k).unwrap_or(1.0);
    let (x, y) = (l as i16 as f32 / k, (l >> 16) as i16 as f32 / k);
    match msg {
        WM_GETOBJECT => return uia::answer(win as isize, w, l).unwrap_or_else(|| DefWindowProcW(win, msg, w, l)),
        WM_NEWS => uia::tell(win as isize),
        WM_PRESS => { if let Some(t) = with(Chat::press_now) { ask(win, t); } }
        WM_PAINT => {
            let mut p: PAINTSTRUCT = zeroed();
            let dc = BeginPaint(win, &mut p);
            with(|c| c.paint(dc, &p.rcPaint));
            EndPaint(win, &p);
        }
        WM_ERASEBKGND => return 1,
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => { let then = with(|c| c.mouse_down(x, y, msg == WM_LBUTTONDBLCLK)); if let Some(t) = then { ask(win, t); } }
        WM_MOUSEMOVE => {
            let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: win, dwHoverTime: 0 };
            TrackMouseEvent(&mut track);
            with(|c| c.mouse_move(x, y));
        }
        0x02A3 /* WM_MOUSELEAVE */ => { with(|c| if c.hot != 0 && c.drag.is_none() { c.hot = 0; c.redraw(); }); }
        WM_LBUTTONUP | WM_CAPTURECHANGED => { with(Chat::mouse_up); }
        WM_MOUSEWHEEL => {
            let mut p = POINT { x: l as i16 as i32, y: (l >> 16) as i16 as i32 };
            ScreenToClient(win, &mut p);
            with(|c| c.wheel(p.x as f32 / k, p.y as f32 / k, (w >> 16) as i16 as f32 / 120.0));
        }
        WM_KEYDOWN => { if let Some(t) = with(|c| c.key_outside(w as u16)) { ask(win, t); } }
        WM_CHAR => {
            // typing goes to the message box, wherever the focus was
            with(|c| if !c.settings && w >= 32 && w != 32 { c.focus = None; SetFocus(c.edit); PostMessageW(c.edit, WM_CHAR, w, l); });
        }
        WM_COMMAND if (w >> 16) as u32 == EN_CHANGE => { with(|c| if l as HWND == c.edit { c.walk = None; c.typed(); }); }
        WM_TIMER => { with(|c| { c.blink = !c.blink; c.redraw_part(c.view()); }); }
        WM_COMMIT => { with(|c| if c.field.as_ref().is_some_and(|f| f.win == w as HWND) { c.commit(l != 0, l == 2); }); }
        WM_ACTIVATE => {
            let on = w & 0xffff != 0;
            with(|c| { c.tell(json!({ "e": "focus", "v": on })); if on { SetFocus(if c.settings { c.win } else { c.edit }); } else { c.pop.clear(); } c.redraw(); });
        }
        WM_CLOSE => { with(|c| c.tell(json!({ "e": "close" }))); }
        _ => return DefWindowProcW(win, msg, w, l),
    }
    0
}

/// The text boxes: Windows does the typing, this only takes the keys that mean something else here.
unsafe extern "system" fn on_box(win: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let pass = || CallWindowProcW(BOX.get().3, win, msg, w, l);
    let field = with(|c| (c.edit != win).then(|| c.field.as_ref().is_some_and(|f| f.area))).flatten();
    let parent = GetParent(win);
    match msg {
        WM_KEYDOWN => {
            if down(VK_CONTROL) && w == b'A' as usize { SendMessageW(win, EM_SETSEL, 0, -1); return 0; }
            if let Some(area) = field {
                match w as u16 {
                    VK_RETURN if !area => { PostMessageW(parent, WM_COMMIT, win as usize, 2); return 0; }
                    VK_ESCAPE => { PostMessageW(parent, WM_COMMIT, win as usize, 0); return 0; }
                    VK_TAB => { PostMessageW(parent, WM_COMMIT, win as usize, 1); PostMessageW(parent, WM_KEYDOWN, VK_TAB as usize, 0); return 0; }
                    _ => {}
                }
            } else if with(|c| c.key(w as u16)) == Some(true) { return 0; }
        }
        // their keys were dealt with above; Windows would beep or write them
        WM_CHAR if matches!(w, 9 | 27 | 1 | 10) || w == 13 && field != Some(true) && !(down(VK_SHIFT) && field.is_none()) => return 0,
        WM_CHAR if w == 127 => {
            // Ctrl+Backspace: the word before the caret
            let (mut a, mut b) = (0u32, 0u32);
            SendMessageW(win, EM_GETSEL, &mut a as *mut u32 as usize, &mut b as *mut u32 as isize);
            if a == b {
                let mut t = vec![0u16; GetWindowTextLengthW(win) as usize + 1];
                GetWindowTextW(win, t.as_mut_ptr(), t.len() as i32);
                while a > 0 && t[a as usize - 1] <= 32 { a -= 1; }
                while a > 0 && t[a as usize - 1] > 32 { a -= 1; }
                SendMessageW(win, EM_SETSEL, a as usize, b as isize);
            }
            SendMessageW(win, EM_REPLACESEL, 1, wide("").as_ptr() as isize);
            return 0;
        }
        WM_MOUSEWHEEL => return SendMessageW(parent, msg, w, l),
        WM_KILLFOCUS => { if field.is_some() { PostMessageW(parent, WM_COMMIT, win as usize, 1); } InvalidateRect(parent, null(), 0); }
        WM_SETFOCUS => { with(|c| if field.is_none() { c.focus = None; }); InvalidateRect(parent, null(), 0); }
        WM_PAINT if field.is_none() && GetWindowTextLengthW(win) == 0 => {
            let out = pass();
            with(|c| {
                let dc = GetDC(win);
                let old = SelectObject(dc, c.font);
                let mix = |i: usize| ((c.theme[2][i] as u32 * 7 + c.theme[0][i] as u32 * 3) / 10) as u8;
                SetTextColor(dc, colorref([mix(0), mix(1), mix(2)]));
                SetBkMode(dc, TRANSPARENT as i32);
                let mut r: RECT = zeroed();
                GetClientRect(win, &mut r);
                let t = wide(&c.hint);
                DrawTextW(dc, t.as_ptr(), -1, &mut r, DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
                SelectObject(dc, old);
                ReleaseDC(win, dc);
            });
            return out;
        }
        _ => {}
    }
    pass()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore] // moves the whole test program to a clipboard of its own, so it runs alone
    fn copies_text() {
        use windows_sys::Win32::System::StationsAndDesktops::*;
        unsafe {
            let station = CreateWindowStationW(null(), 0, 0x37f, null());
            assert!(!station.is_null() && SetProcessWindowStation(station) != 0);
            let desk = CreateDesktopW(wide("test").as_ptr(), null(), null(), 0, 0x1ff, null());
            assert!(!desk.is_null() && SetThreadDesktop(desk) != 0);
            let win = CreateWindowExW(0, wide("STATIC").as_ptr(), null(), 0, 0, 0, 1, 1, null_mut(), null_mut(), null_mut(), null());
            copy(win, "one\ntwo \u{1F389}");
            assert!(OpenClipboard(win) != 0);
            let p: *const u16 = GlobalLock(GetClipboardData(13)).cast();
            assert!(!p.is_null());
            let n = (0..).find(|i| *p.add(*i) == 0).unwrap();
            assert_eq!(String::from_utf16_lossy(std::slice::from_raw_parts(p, n)), "one\r\ntwo \u{1F389}");
            CloseClipboard();
        }
    }

    #[test]
    fn slider_numbers_look_like_the_page_wrote_them() {
        assert_eq!(number(0.7000000001, 0.05), "0.70");
        assert_eq!(number(35.0, 5.0), "35");
        assert_eq!(number(1.0, 0.1), "1.0");
    }

    #[test]
    fn a_list_keeps_only_the_rows_the_page_has() {
        crate::audio::init(); let ink = Ink::new(&[[0; 3]; 6], 1.0, 9, 9).unwrap();
        let mut l = List::default();
        let row = |i: u64, s: &str| json!({ "i": i, "t": "div", "c": "msg pet", "k": [s] });
        l.take(&json!({ "order": [1, 2], "set": [row(1, "a"), row(2, "b")] }));
        l.lay_out(&ink, 300.0);
        let total = l.total;
        l.take(&json!({ "order": [2, 3], "set": [row(3, "c")] }));
        l.lay_out(&ink, 300.0);
        assert_eq!((l.nodes.len(), l.drawn.len(), l.total), (2, 2, total));
        assert_eq!(l.seen(Rect::new(0.0, 0.0, 300.0, 40.0)).count(), 1);
    }
}
