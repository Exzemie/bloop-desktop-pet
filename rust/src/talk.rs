//! Hold the Copilot key to talk. The key sends Win+Shift+F23, which Windows keeps for itself, so a keyboard hook swallows F23
//! (Copilot then does not open) and notes whether it is down.
//! Reacting to typing (off unless turned on) uses the same kind of hook. It only counts: which key it was is never looked at.
//! What was said goes to today's app through a pipe, straight from memory.
use crate::wide;
use std::{
    hash::{BuildHasher, Hasher, RandomState},
    mem::zeroed,
    ptr::{null, null_mut},
    sync::{atomic::{AtomicBool, AtomicU32, Ordering::Relaxed}, mpsc::{channel, Sender}},
    thread::{spawn, JoinHandle},
};
use windows_sys::Win32::{
    Foundation::*,
    Storage::FileSystem::{FlushFileBuffers, WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX},
    System::{LibraryLoader::GetModuleHandleW, Pipes::*, Threading::GetCurrentThreadId},
    UI::{Input::KeyboardAndMouse::VK_F23, WindowsAndMessaging::*},
};

/// Whether the Copilot key is held right now.
pub static HELD: AtomicBool = AtomicBool::new(false);
/// Keys pressed and wheel turns since the pet last looked.
pub static KEYS: AtomicU32 = AtomicU32::new(0);
pub static WHEEL: AtomicU32 = AtomicU32::new(0);

unsafe extern "system" fn count_key(n: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    let real = |l| (*(l as *const KBDLLHOOKSTRUCT)).flags & LLKHF_INJECTED == 0 || cfg!(feature = "test-keys");
    if n >= 0 && matches!(w as u32, WM_KEYDOWN | WM_SYSKEYDOWN) && real(l) { KEYS.fetch_add(1, Relaxed); }
    CallNextHookEx(null_mut(), n, w, l)
}
unsafe extern "system" fn count_wheel(n: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if n >= 0 && w as u32 == WM_MOUSEWHEEL { WHEEL.fetch_add(1, Relaxed); }
    CallNextHookEx(null_mut(), n, w, l)
}

unsafe extern "system" fn on_key(n: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if n >= 0 {
        let k = &*(l as *const KBDLLHOOKSTRUCT);
        let real = k.flags & LLKHF_INJECTED == 0 || cfg!(feature = "test-keys");
        if k.vkCode == VK_F23 as u32 && real {
            HELD.store(matches!(w as u32, WM_KEYDOWN | WM_SYSKEYDOWN), Relaxed);
            return 1;
        }
    }
    CallNextHookEx(null_mut(), n, w, l)
}

/// Watches until dropped. On its own thread, because Windows drops a hook that is slow to answer.
pub struct Key { thread: Option<JoinHandle<()>>, id: u32 }

impl Key {
    pub fn copilot() -> Option<Self> { Self::watch(vec![(WH_KEYBOARD_LL, Some(on_key))]) }
    pub fn typing() -> Option<Self> { Self::watch(vec![(WH_KEYBOARD_LL, Some(count_key)), (WH_MOUSE_LL, Some(count_wheel))]) }

    fn watch(wanted: Vec<(i32, HOOKPROC)>) -> Option<Self> {
        let (tx, rx) = channel();
        let thread = spawn(move || unsafe {
            let hooks: Vec<HHOOK> = wanted.iter().map(|(kind, f)| SetWindowsHookExW(*kind, *f, GetModuleHandleW(null()), 0)).filter(|h| !h.is_null()).collect();
            let _ = tx.send(if hooks.is_empty() { 0 } else { GetCurrentThreadId() });
            if hooks.is_empty() { return; }
            let mut m: MSG = zeroed();
            while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {}
            for h in hooks { UnhookWindowsHookEx(h); }
            HELD.store(false, Relaxed);
        });
        let id = rx.recv().ok().filter(|id| *id != 0)?;
        Some(Key { thread: Some(thread), id })
    }
}
impl Drop for Key {
    fn drop(&mut self) {
        unsafe { PostThreadMessageW(self.id, WM_QUIT, 0, 0); }
        if let Some(t) = self.thread.take() { let _ = t.join(); }
    }
}

/// One-way pipe to today's app. What is sent before it connects waits.
pub struct Line { pub name: String, tx: Option<Sender<Vec<u8>>> }

impl Line {
    pub fn open() -> Option<Self> {
        let name = format!(r"\\.\pipe\bloop-{:016x}", RandomState::new().build_hasher().finish());
        // one reader only, from this PC, and nobody else can have taken the name before us
        let pipe = unsafe { CreateNamedPipeW(wide(&name).as_ptr(), PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS, 1, 1 << 16, 0, 0, null()) };
        if pipe == INVALID_HANDLE_VALUE { return None; }
        let (tx, rx) = channel::<Vec<u8>>();
        let pipe = pipe as usize; // a handle may be used from any thread
        spawn(move || unsafe {
            let pipe = pipe as HANDLE;
            if ConnectNamedPipe(pipe, null_mut()) != 0 || GetLastError() == ERROR_PIPE_CONNECTED {
                'all: for msg in rx {
                    let mut at = 0;
                    while at < msg.len() {
                        let mut n = 0;
                        if WriteFile(pipe, msg[at..].as_ptr(), (msg.len() - at) as u32, &mut n, null_mut()) == 0 { break 'all; }
                        at += n as usize;
                    }
                }
                FlushFileBuffers(pipe);
            }
            CloseHandle(pipe);
        });
        Some(Line { name, tx: Some(tx) })
    }
    /// `down`, `note <text>` or `audio <bytes>` followed by the samples.
    pub fn send(&self, head: &str, body: &[u8]) {
        if let Some(tx) = &self.tx { let _ = tx.send([head.as_bytes(), b"\n", body].concat()); }
    }
}
impl Drop for Line {
    // if the app never connected, connect ourselves so the waiting thread can end
    fn drop(&mut self) { self.tx = None; let _ = std::fs::File::open(&self.name); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn the_line_delivers_what_was_sent_before_connecting() {
        let line = Line::open().unwrap();
        line.send("down", &[]);
        line.send("audio 3", &[1, 2, 3]);
        let mut app = std::fs::File::open(&line.name).unwrap();
        let mut got = [0u8; 16];
        app.read_exact(&mut got).unwrap();
        assert_eq!(&got, b"down\naudio 3\n\x01\x02\x03");
        assert!(std::fs::File::open(&line.name).is_err(), "only one reader");
    }
}
