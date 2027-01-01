//! Bloop's hands: `bloop-pet.exe --hands`. Today's app starts it while Bloop works on the computer, instead of PowerShell and
//! two hidden browser windows. control.js (keptShell) sends one line per request, "id<tab>what<tab>NAME=base64...", and gets
//! "@@id<tab>error<tab>answer" back, both in base64. It ends when the app closes its input.
use crate::{audio, eyes, pointer, wide};
use std::{collections::HashMap, io::{BufRead, Write}, mem::zeroed, ptr::null_mut, thread::sleep, time::Duration};
use windows::{core::{Interface, BSTR}, Win32::{System::Variant::VARIANT, UI::Accessibility::*}};
use windows_sys::Win32::{
    Foundation::*, Graphics::{Dwm::*, Gdi::ScreenToClient},
    System::Threading::*,
    UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

pub type Res<T> = Result<T, String>;
pub const GONE: &str = "The window Bloop was working in is closed.";

/// The values of one request.
pub struct Ask(HashMap<String, String>);
impl Ask {
    pub fn text(&self, k: &str) -> &str { self.0.get(k).map_or("", |s| s) }
    pub fn int(&self, k: &str) -> i32 { self.text(k).parse().unwrap_or(0) }
    fn window(&self) -> HWND { self.text("B_HWND").parse::<isize>().unwrap_or(0) as HWND }
}

pub fn run() {
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2); }
    audio::init(); // COM
    let mut eyes = eyes::Eyes::new();
    let pointer = pointer::Pointer::start();
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let mut parts = line.split('\t');
        let (id, what) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
        let ask = Ask(parts.filter_map(|p| p.split_once('=')).map(|(k, v)| (k.into(), String::from_utf8_lossy(&unb64(v)).into_owned())).collect());
        let done = match what {
            "m" => mouse(&ask),
            "k" => keys(ask.text("B_KEYS")),
            "t" => type_text(ask.text("B_TEXT")),
            "v" => repeat_keys(ask.text("B_SEQ")),
            "w" => Ok(windows(0).into_iter().map(|w| format!("{}: {}", w.app, w.title)).collect::<Vec<_>>().join("\n")),
            "f" => focus(ask.text("B_T")),
            "b" => background(&ask),
            "e" => eyes::elements(ask.window(), ask.int("B_PID") as u32),
            "s" => eyes.look(&ask),
            "p" => { pointer.tell(ask.text("B_J")); Ok(String::new()) }
            _ => Err("unknown request".into()),
        };
        let (err, out) = match done { Ok(o) => (String::new(), o), Err(e) => (if e.is_empty() { "failed".into() } else { e }, String::new()) };
        let mut to = std::io::stdout().lock();
        if writeln!(to, "@@{id}\t{}\t{}", b64(err.as_bytes()), b64(out.as_bytes())).and_then(|_| to.flush()).is_err() { return; }
    }
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
pub fn b64(d: &[u8]) -> String {
    let mut out = String::with_capacity(d.len().div_ceil(3) * 4);
    for c in d.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 { out.push(if i > c.len() { '=' } else { B64[(n >> (18 - 6 * i) & 63) as usize] as char }); }
    }
    out
}
pub fn unb64(s: &str) -> Vec<u8> {
    let (mut out, mut n, mut bits) = (vec![], 0u32, 0);
    for v in s.bytes().filter_map(|b| B64.iter().position(|x| *x == b)) {
        n = n << 6 | v as u32;
        bits += 6;
        if bits >= 8 { bits -= 8; out.push((n >> bits) as u8); }
    }
    out
}
fn rest(ms: u64) { sleep(Duration::from_millis(ms)); }

// ---- the user's own mouse and keyboard ----

/// There is one real pointer, so Bloop borrows it for the action and puts it back where the user left it.
fn mouse(a: &Ask) -> Res<String> {
    let (x, y) = (a.int("B_X"), a.int("B_Y"));
    let send = |flags: u32, data: i32| unsafe { mouse_event(flags, 0, 0, data, 0) };
    unsafe {
        let mut home: POINT = zeroed();
        GetCursorPos(&mut home);
        if SetCursorPos(x, y) == 0 { return Err("Windows did not let Bloop move the mouse.".into()); }
        match a.text("B_ACT") {
            "click" => {
                let down = match a.text("B_BTN") { "right" => MOUSEEVENTF_RIGHTDOWN, "middle" => MOUSEEVENTF_MIDDLEDOWN, _ => MOUSEEVENTF_LEFTDOWN };
                for _ in 0..a.int("B_N") { send(down, 0); send(down * 2, 0); rest(60); }
            }
            "scroll" => send(MOUSEEVENTF_WHEEL, a.int("B_AMT")),
            "drag" => {
                let (x2, y2) = (a.int("B_X2"), a.int("B_Y2"));
                send(MOUSEEVENTF_LEFTDOWN, 0);
                rest(60);
                for i in 1..=20 { SetCursorPos(x + (x2 - x) * i / 20, y + (y2 - y) * i / 20); rest(18); }
                send(MOUSEEVENTF_LEFTUP, 0);
            }
            _ => {}
        }
        rest(40);
        SetCursorPos(home.x, home.y);
    }
    Ok(String::new())
}

fn key(vk: u16, flags: u32) { unsafe { keybd_event(vk as u8, MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) as u8, flags, 0) } }
/// "17:0,84:0" (key : extended): all down in order, then all up in reverse.
fn keys(spec: &str) -> Res<String> {
    let all: Vec<(u16, u32)> = spec.split(',').filter_map(|p| p.split_once(':')).filter_map(|(v, e)| Some((v.parse().ok()?, e.parse().ok()?))).collect();
    if all.is_empty() { return Err("no keys".into()); }
    for k in &all { key(k.0, k.1); rest(15); }
    for k in all.iter().rev() { key(k.0, k.1 | KEYEVENTF_KEYUP); rest(15); }
    Ok(String::new())
}
/// "174:50,175:20" (key : times), for the volume keys.
fn repeat_keys(spec: &str) -> Res<String> {
    for (vk, times) in spec.split(',').filter_map(|p| p.split_once(':')).filter_map(|(v, n)| Some((v.parse::<u16>().ok()?, n.parse::<u32>().ok()?))) {
        for _ in 0..times.min(100) { key(vk, KEYEVENTF_EXTENDEDKEY); key(vk, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP); rest(8); }
    }
    Ok(String::new())
}

/// Presses real keys where the keyboard has them, since games and shortcuts listen for those; other characters are sent as text.
fn type_text(text: &str) -> Res<String> {
    unsafe {
        let layout = GetKeyboardLayout(GetWindowThreadProcessId(GetForegroundWindow(), null_mut()));
        let caps = GetKeyState(VK_CAPITAL as i32) & 1 != 0;
        for (i, c) in text.replace("\r\n", "\n").encode_utf16().enumerate() {
            let c = if c == 13 { 10 } else { c };
            let found = match c { 10 => VK_RETURN as i16, 9 => VK_TAB as i16, _ => VkKeyScanExW(c, layout) };
            let (vk, mut with) = ((found & 0xff) as u16, found >> 8);
            let dead = MapVirtualKeyExW(vk as u32, MAPVK_VK_TO_CHAR, layout) & 0x8000_0000 != 0; // waits for a second letter, like ^ on some keyboards
            if found == -1 || dead || with & !7 != 0 {
                let mut input: [INPUT; 2] = zeroed();
                for (n, i) in input.iter_mut().enumerate() {
                    i.r#type = INPUT_KEYBOARD;
                    i.Anonymous.ki = KEYBDINPUT { wVk: 0, wScan: c, dwFlags: KEYEVENTF_UNICODE | if n == 1 { KEYEVENTF_KEYUP } else { 0 }, time: 0, dwExtraInfo: 0 };
                }
                if SendInput(2, input.as_ptr(), size_of::<INPUT>() as i32) != 2 { return Err("Windows blocked the typing.".into()); }
            } else {
                if caps && (VK_A..=VK_Z).contains(&vk) { with ^= 1; }
                let held: Vec<u16> = [(1, VK_SHIFT), (2, VK_CONTROL), (4, VK_MENU)].into_iter().filter(|m| with & m.0 != 0).map(|m| m.1).collect();
                for m in &held { key(*m, 0); }
                key(vk, 0);
                key(vk, KEYEVENTF_KEYUP);
                for m in held.iter().rev() { key(*m, KEYEVENTF_KEYUP); }
            }
            if i % 8 == 7 { rest(1); } // long texts: let the app keep up
        }
    }
    rest(30);
    Ok(String::new())
}

// ---- windows ----

pub struct Win { pub hwnd: HWND, pub app: String, pub title: String }

pub fn title(h: HWND) -> String {
    let mut t = [0u16; 512];
    let n = unsafe { GetWindowTextW(h, t.as_mut_ptr(), 512) };
    String::from_utf16_lossy(&t[..n.max(0) as usize])
}
pub fn owner(h: HWND) -> u32 { let mut pid = 0; unsafe { GetWindowThreadProcessId(h, &mut pid); } pid }
pub fn cloaked(h: HWND) -> bool {
    let mut c = 0u32;
    unsafe { DwmGetWindowAttribute(h, DWMWA_CLOAKED as u32, (&mut c as *mut u32).cast(), 4) == 0 && c != 0 }
}
pub fn style(h: HWND) -> u32 { unsafe { GetWindowLongW(h, GWL_EXSTYLE) as u32 } }
/// The visible frame, without the invisible resize borders GetWindowRect includes.
pub fn frame(h: HWND) -> RECT {
    let mut r: RECT = unsafe { zeroed() };
    unsafe { if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS as u32, (&mut r as *mut RECT).cast(), 16) != 0 { GetWindowRect(h, &mut r); } }
    r
}

/// Open windows with a title, front to back, without those of process `skip`.
fn windows(skip: u32) -> Vec<Win> {
    let mut out = vec![];
    unsafe {
        let mut h = GetTopWindow(null_mut());
        while !h.is_null() {
            if IsWindowVisible(h) != 0 && GetWindow(h, GW_OWNER).is_null() && style(h) & WS_EX_TOOLWINDOW == 0 && !cloaked(h) && owner(h) != skip {
                let title = title(h);
                let mut class = [0u16; 64];
                GetClassNameW(h, class.as_mut_ptr(), 64);
                if !title.trim().is_empty() && !String::from_utf16_lossy(&class).starts_with("Progman") { out.push(Win { hwnd: h, app: app_name(owner(h)), title }); }
            }
            h = GetWindow(h, GW_HWNDNEXT);
        }
    }
    out
}
fn app_name(pid: u32) -> String {
    let (mut path, mut len) = ([0u16; 1024], 1024u32);
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if p.is_null() { return String::new(); }
        let ok = QueryFullProcessImageNameW(p, 0, path.as_mut_ptr(), &mut len);
        CloseHandle(p);
        if ok == 0 { return String::new(); }
    }
    let path = String::from_utf16_lossy(&path[..len as usize]);
    let file = path.rsplit('\\').next().unwrap_or("");
    file.strip_suffix(".exe").unwrap_or(file).to_string()
}
fn find_window(text: &str, skip: u32) -> Res<Win> {
    let t = text.to_lowercase();
    windows(skip).into_iter().find(|w| w.title.to_lowercase().contains(&t) || w.app.to_lowercase().contains(&t)).ok_or("No open window matches that title.".into())
}
fn focus(text: &str) -> Res<String> {
    let w = find_window(text, 0)?;
    unsafe {
        if IsIconic(w.hwnd) != 0 { ShowWindow(w.hwnd, SW_RESTORE); }
        // Windows lets a program bring a window forward only right after input from it: a mouse event that does nothing
        let input: INPUT = zeroed();
        SendInput(1, &input, size_of::<INPUT>() as i32);
        SetForegroundWindow(w.hwnd);
        for _ in 0..20 { if front(w.hwnd) { return Ok(w.title); } rest(25); }
    }
    Err("Windows did not let that window come to the front.".into())
}
fn front(h: HWND) -> bool { unsafe { GetAncestor(GetForegroundWindow(), GA_ROOT) == GetAncestor(h, GA_ROOT) } }

// ---- one window, without the user's mouse and keyboard ----
// Buttons, links, tabs and checkboxes are pressed through UI Automation; fields take text through it too; anything else gets
// window messages sent straight to that window. Those carry no ctrl, alt or shift, so shortcuts need the window in front.

fn at(x: i32, y: i32) -> LPARAM { (y << 16 | x & 0xffff) as isize }
/// The innermost child of the window under a screen point, never a window that happens to cover it; and the point inside it.
fn deep(mut h: HWND, x: i32, y: i32) -> (HWND, POINT) {
    let mut p = POINT { x, y };
    unsafe {
        for _ in 0..20 {
            p = POINT { x, y };
            ScreenToClient(h, &mut p);
            let c = ChildWindowFromPointEx(h, p, CWP_SKIPINVISIBLE | CWP_SKIPTRANSPARENT);
            if c.is_null() || c == h { break; }
            h = c;
        }
    }
    (h, p)
}
/// Where the app has its keyboard focus: its own, which it keeps in the background.
fn focused(top: HWND, a: &Ask) -> HWND {
    unsafe {
        let mut g: GUITHREADINFO = zeroed();
        g.cbSize = size_of::<GUITHREADINFO>() as u32;
        if GetGUIThreadInfo(GetWindowThreadProcessId(top, null_mut()), &mut g) != 0 {
            if !g.hwndFocus.is_null() { return g.hwndFocus; }
            if !g.hwndCaret.is_null() { return g.hwndCaret; }
        }
    }
    if a.text("B_N") == "1" { deep(top, a.int("B_X"), a.int("B_Y")).0 } else { top }
}
fn deliver(h: HWND, m: u32, w: usize, l: isize) { let mut r = 0; unsafe { SendMessageTimeoutW(h, m, w, l, SMTO_ABORTIFHUNG, 2000, &mut r); } }
/// Chromium takes the focus off its page once another window is in front, and then drops keys. Telling its window it is
/// active (it does not come forward) puts the focus back.
fn wake(top: HWND) {
    if front(top) { return; }
    let mut class = [0u16; 64];
    unsafe { GetClassNameW(top, class.as_mut_ptr(), 64); }
    if String::from_utf16_lossy(&class).starts_with("Chrome_WidgetWin") { deliver(top, WM_ACTIVATE, 1, 0); }
}
const UP: isize = 0xC000_0000u32 as i32 as isize;
fn scan(vk: u32) -> isize { (1 | unsafe { MapVirtualKeyW(vk, MAPVK_VK_TO_VSC) } << 16) as isize }
/// Letters, digits and Enter go as key down, character, key up, in order, so games like Wordle get them and the letter keeps
/// its case. Sent, not posted, or the app would turn the key down into a second copy. Others go as the character alone.
fn chars(h: HWND, text: &str) {
    for c in text.encode_utf16().map(|c| if c == 10 { 13 } else { c }) {
        let k = unsafe { VkKeyScanW(c) };
        let (vk, l) = ((k & 0xff) as u32, scan((k & 0xff) as u32));
        let press = k != -1 && c < 128 && ((c as u8).is_ascii_alphanumeric() || c == 13);
        if press { deliver(h, WM_KEYDOWN, vk as usize, l); }
        deliver(h, WM_CHAR, c as usize, l);
        if press { deliver(h, WM_KEYUP, vk as usize, l | UP); }
    }
}

pub fn automation() -> Res<IUIAutomation> {
    use windows::Win32::System::Com::*;
    unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }.map_err(|e| e.message())
}
pub fn root(ui: &IUIAutomation, h: HWND) -> Res<IUIAutomationElement> {
    unsafe { ui.ElementFromHandle(windows::Win32::Foundation::HWND(h)) }.map_err(|e| e.message())
}
/// One line, without double spaces.
pub fn tidy(name: &BSTR) -> String { name.to_string().split_whitespace().collect::<Vec<_>>().join(" ") }

/// The element under the point: the smallest of the asked type (preferring the listed name), or with no type the smallest
/// one that can be pressed or typed into.
fn find(ui: &IUIAutomation, h: HWND, a: &Ask) -> windows::core::Result<Option<IUIAutomationElement>> {
    let (x, y, name) = (a.int("B_X"), a.int("B_Y"), a.text("B_NAME"));
    unsafe {
        let cond = match a.text("B_TYPE") {
            "" => {
                let any = [UIA_IsInvokePatternAvailablePropertyId, UIA_IsTogglePatternAvailablePropertyId, UIA_IsSelectionItemPatternAvailablePropertyId,
                    UIA_IsExpandCollapsePatternAvailablePropertyId, UIA_IsValuePatternAvailablePropertyId];
                let any: Vec<_> = any.into_iter().map(|p| ui.CreatePropertyCondition(p, &VARIANT::from(true)).ok()).collect();
                ui.CreateOrConditionFromNativeArray(&any)?
            }
            t => match eyes::KINDS.iter().find(|k| k.1 == t) {
                Some(k) => ui.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(k.0))?,
                None => return Ok(None),
            },
        };
        let cache = ui.CreateCacheRequest()?;
        cache.AddProperty(UIA_NamePropertyId)?;
        cache.AddProperty(UIA_BoundingRectanglePropertyId)?;
        let all = ui.ElementFromHandle(windows::Win32::Foundation::HWND(h))?.FindAllBuildCache(TreeScope_Descendants, &cond, &cache)?;
        let mut best = (f64::MAX, None);
        for e in (0..all.Length()?).filter_map(|i| all.GetElement(i).ok()) {
            let b = e.CachedBoundingRectangle()?;
            if b.right <= b.left || b.bottom <= b.top || x < b.left - 3 || x > b.right + 3 || y < b.top - 3 || y > b.bottom + 3 { continue; }
            let other = !name.is_empty() && !tidy(&e.CachedName().unwrap_or_default()).starts_with(name);
            let size = (b.right - b.left) as f64 * (b.bottom - b.top) as f64 * if other { 4.0 } else { 1.0 };
            if size < best.0 { best = (size, Some(e)); }
        }
        Ok(best.1)
    }
}
fn pattern<T: Interface>(e: &IUIAutomationElement, id: UIA_PATTERN_ID) -> Option<T> { unsafe { e.GetCurrentPatternAs(id).ok() } }

fn background(a: &Ask) -> Res<String> {
    let (h, x, y, op) = (a.window(), a.int("B_X"), a.int("B_Y"), a.text("B_OP"));
    if op != "pick" && unsafe { IsWindow(h) } == 0 { return Err(GONE.into()); }
    let ok = |s: &str| Ok(s.to_string());
    let said = |e: windows::core::Error| e.message();
    match op {
        "click" => {
            let (to, p) = deep(h, x, y);
            let (down, held) = match a.int("B_BTN") { 1 => (WM_RBUTTONDOWN, 2), 2 => (WM_MBUTTONDOWN, 0x10), _ => (WM_LBUTTONDOWN, 1) };
            unsafe {
                PostMessageW(to, WM_MOUSEMOVE, 0, at(p.x, p.y));
                for i in 0..a.int("B_N") { PostMessageW(to, if i == 1 { down + 2 } else { down }, held, at(p.x, p.y)); PostMessageW(to, down + 1, 0, at(p.x, p.y)); }
            }
            ok("posted")
        }
        "element" => unsafe {
            let Some(e) = find(&automation()?, h, a).map_err(said)? else { return ok("none") };
            let kind = e.CurrentControlType().map_err(said)?;
            // a field: nothing to press, text goes in with "value"
            if kind == UIA_EditControlTypeId { return ok("field\tEdit"); }
            if kind == UIA_DocumentControlTypeId { return ok("field\tDocument"); }
            if let Some(p) = pattern::<IUIAutomationInvokePattern>(&e, UIA_InvokePatternId) { return p.Invoke().map(|_| "invoke".into()).map_err(said); }
            if let Some(p) = pattern::<IUIAutomationTogglePattern>(&e, UIA_TogglePatternId) { return p.Toggle().map(|_| "toggle".into()).map_err(said); }
            if let Some(p) = pattern::<IUIAutomationSelectionItemPattern>(&e, UIA_SelectionItemPatternId) { return p.Select().map(|_| "select".into()).map_err(said); }
            if let Some(p) = pattern::<IUIAutomationExpandCollapsePattern>(&e, UIA_ExpandCollapsePatternId) {
                let open = p.CurrentExpandCollapseState().map_err(said)? == ExpandCollapseState_Expanded;
                return if open { p.Collapse() } else { p.Expand() }.map(|_| "expand".into()).map_err(said);
            }
            ok("none")
        },
        "value" => unsafe {
            let Some(e) = find(&automation()?, h, a).map_err(said)? else { return ok("none") };
            if e.CurrentIsPassword().map_err(said)?.as_bool() { return ok("none"); }
            let Some(p) = pattern::<IUIAutomationValuePattern>(&e, UIA_ValuePatternId) else { return ok("none") };
            if p.CurrentIsReadOnly().map_err(said)?.as_bool() { return ok("none"); }
            let now = p.CurrentValue().map_err(said)?.to_string();
            p.SetValue(&BSTR::from(now + a.text("B_TEXT"))).map(|_| "ok".into()).map_err(said)
        },
        "scroll" => unsafe {
            // the smallest scrollable area under the point; wheel messages when that does not move it
            let amount = a.int("B_AMT");
            let ui = automation()?;
            let moved = || -> windows::core::Result<bool> {
                let can = ui.CreatePropertyCondition(UIA_IsScrollPatternAvailablePropertyId, &VARIANT::from(true))?;
                let all = ui.ElementFromHandle(windows::Win32::Foundation::HWND(h))?.FindAll(TreeScope_Subtree, &can)?;
                let mut best: (f64, Option<IUIAutomationScrollPattern>) = (f64::MAX, None);
                for e in (0..all.Length()?).filter_map(|i| all.GetElement(i).ok()) {
                    let Ok(b) = e.CurrentBoundingRectangle() else { continue };
                    let size = (b.right - b.left) as f64 * (b.bottom - b.top) as f64;
                    if x < b.left || x > b.right || y < b.top || y > b.bottom || size <= 0.0 || size >= best.0 { continue; }
                    if let Some(p) = pattern::<IUIAutomationScrollPattern>(&e, UIA_ScrollPatternId) { if p.CurrentVerticallyScrollable()?.as_bool() { best = (size, Some(p)); } }
                }
                let Some(p) = best.1 else { return Ok(false) };
                let before = p.CurrentVerticalScrollPercent()?;
                for _ in 0..(amount.abs() * 3).min(150) { p.Scroll(ScrollAmount_NoAmount, if amount > 0 { ScrollAmount_SmallIncrement } else { ScrollAmount_SmallDecrement })?; }
                Ok(p.CurrentVerticalScrollPercent()? != before)
            };
            if moved().unwrap_or(false) { return ok("pattern"); }
            PostMessageW(deep(h, x, y).0, WM_MOUSEWHEEL, ((-120 * amount & 0xffff) << 16) as usize, at(x, y));
            ok("wheel")
        },
        "chars" => { wake(h); chars(focused(h, a), a.text("B_TEXT")); ok("posted") }
        "key" => {
            wake(h);
            let (to, vk) = (focused(h, a), a.int("B_VK") as u32);
            let l = scan(vk) | if a.text("B_EXT") == "1" { 1 << 24 } else { 0 };
            unsafe { PostMessageW(to, WM_KEYDOWN, vk as usize, l); PostMessageW(to, WM_KEYUP, vk as usize, l | UP); }
            ok("posted")
        }
        "front" => ok(if front(h) { "1" } else { "0" }),
        "pick" => {
            // a window to work in; a minimized one is restored without taking the focus
            let w = find_window(a.text("B_T"), a.int("B_PID") as u32)?;
            unsafe { if IsIconic(w.hwnd) != 0 { ShowWindow(w.hwnd, SW_SHOWNOACTIVATE); } }
            Ok(format!("{}\t{}", w.hwnd as isize, w.title))
        }
        _ => Err("unknown request".into()),
    }
}

/// A click-through window above everything, left out of screenshots, for Bloop's own pointer.
pub fn overlay(name: &str) -> HWND {
    unsafe {
        let class = wide(name);
        let mut wc: WNDCLASSW = zeroed();
        wc.lpfnWndProc = Some(DefWindowProcW);
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc);
        let h = CreateWindowExW(WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, class.as_ptr(), wide("Bloop").as_ptr(), WS_POPUP, 0, 0, 1, 1, null_mut(), null_mut(), null_mut(), std::ptr::null());
        SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE);
        h
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_both_ways() {
        for (plain, coded) in [("", ""), ("a", "YQ=="), ("ab", "YWI="), ("abc", "YWJj"), ("h\u{e9}llo", "aMOpbGxv")] {
            assert_eq!(b64(plain.as_bytes()), coded);
            assert_eq!(unb64(coded), plain.as_bytes());
        }
    }
}
