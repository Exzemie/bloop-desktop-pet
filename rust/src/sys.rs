//! What the chat's code asks of Windows (js/host.js): questions, files to choose, the clipboard, screens, saved keys, dates.
use crate::{hands::{b64, unb64}, wide};
use serde_json::{json, Value};
use std::{fs, mem::zeroed, path::Path, ptr::{null, null_mut}};
use windows::{core::PCWSTR, Win32::{System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER}, UI::Shell::{Common::COMDLG_FILTERSPEC, FileOpenDialog, IFileOpenDialog, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, SIGDN_FILESYSPATH}}};
use windows_sys::{core::GUID, Win32::{
    Foundation::*,
    Globalization::{GetTimeFormatEx, TIME_NOSECONDS},
    Graphics::Gdi::*,
    Security::Cryptography::*,
    Storage::FileSystem::*,
    System::{ApplicationInstallationAndServicing::*, DataExchange::*, LibraryLoader::{GetProcAddress, LoadLibraryW}, Memory::*, Registry::*, SystemInformation::*, Time::*},
    UI::{Controls::*, HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI}, Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO}, Shell::*, WindowsAndMessaging::*},
}};

pub type Res<T> = Result<T, String>;

// ---- dates ----

/// Minutes between UTC and local time at a moment (ms since 1970), by the clock changes of that year.
pub fn offset(ms: f64) -> i32 {
    unsafe {
        let whole = |t: FILETIME| (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64;
        let at = ((ms + 11_644_473_600_000.0).clamp(0.0, 9e14) * 10_000.0) as u64;
        let (mut utc, mut local, mut back): (SYSTEMTIME, SYSTEMTIME, FILETIME) = zeroed();
        FileTimeToSystemTime(&FILETIME { dwLowDateTime: at as u32, dwHighDateTime: (at >> 32) as u32 }, &mut utc);
        if SystemTimeToTzSpecificLocalTimeEx(null(), &utc, &mut local) == 0 || SystemTimeToFileTime(&local, &mut back) == 0 { return 0; }
        ((whole(back) as f64 - at as f64) / 600_000_000.0).round() as i32
    }
}
/// "2:05 PM" or "14:05", as the user has it in Windows.
pub fn clock(hour: u16, minute: u16) -> String {
    let t = SYSTEMTIME { wHour: hour, wMinute: minute, wYear: 2026, wMonth: 1, wDay: 1, ..Default::default() };
    let mut out = [0u16; 32];
    let n = unsafe { GetTimeFormatEx(null(), TIME_NOSECONDS, &t, null(), out.as_mut_ptr(), 32) };
    String::from_utf16_lossy(&out[..n.saturating_sub(1).max(0) as usize])
}

// ---- keys the user saved for AI providers ----

/// Electron's way of storing a secret, so that both programs can read it: AES-256-GCM, with a key in "Local State" that only
/// this Windows user can open.
pub struct Vault([u8; 32]);
impl Vault {
    /// Makes the key, as Electron does at its first start, if there is none yet.
    pub fn open(data: &Path) -> Option<Self> {
        let file = data.join("Local State");
        let text = fs::read(&file).ok();
        let mut state: Value = match &text { Some(t) => serde_json::from_slice(t).ok()?, None => json!({}) }; // never over a file we cannot read
        if let Some(k) = state["os_crypt"]["encrypted_key"].as_str() {
            return Some(Vault(windows_opens(unb64(k).strip_prefix(b"DPAPI")?, false)?.try_into().ok()?));
        }
        let mut key = [0u8; 32];
        if unsafe { BCryptGenRandom(null_mut(), key.as_mut_ptr(), 32, BCRYPT_USE_SYSTEM_PREFERRED_RNG) } != 0 { return None; }
        state["os_crypt"]["encrypted_key"] = b64(&[b"DPAPI".as_slice(), &windows_opens(&key, true)?].concat()).into();
        let tmp = data.join("Local State.tmp");
        fs::create_dir_all(data).ok()?;
        fs::write(&tmp, state.to_string()).and_then(|_| fs::rename(&tmp, &file)).ok()?;
        Some(Vault(key))
    }
    pub fn lock(&self, text: &str) -> Option<Vec<u8>> {
        let mut nonce = [0u8; 12];
        if unsafe { BCryptGenRandom(null_mut(), nonce.as_mut_ptr(), 12, BCRYPT_USE_SYSTEM_PREFERRED_RNG) } != 0 { return None; }
        let (data, tag) = self.aes(&nonce, text.as_bytes(), None)?;
        Some([b"v10".as_slice(), &nonce, &data, &tag].concat())
    }
    pub fn unlock(&self, locked: &[u8]) -> Option<String> {
        let body = locked.strip_prefix(b"v10").filter(|b| b.len() >= 28)?;
        let (data, tag) = body[12..].split_at(body.len() - 28);
        String::from_utf8(self.aes(body[..12].try_into().ok()?, data, Some(tag.try_into().ok()?))?.0).ok()
    }
    /// With a tag it opens, and fails if anything was changed; without one it closes.
    fn aes(&self, nonce: &[u8; 12], data: &[u8], tag: Option<[u8; 16]>) -> Option<(Vec<u8>, [u8; 16])> {
        unsafe {
            let (mut alg, mut key) = (null_mut(), null_mut());
            if BCryptOpenAlgorithmProvider(&mut alg, BCRYPT_AES_ALGORITHM, null(), 0) != 0 { return None; }
            let gcm = wide("ChainingModeGCM");
            let ok = BCryptSetProperty(alg, wide("ChainingMode").as_ptr(), gcm.as_ptr().cast(), gcm.len() as u32 * 2, 0) == 0 && BCryptGenerateSymmetricKey(alg, &mut key, null_mut(), 0, self.0.as_ptr(), 32, 0) == 0;
            let (mut nonce, mut mark, mut out, mut n) = (*nonce, tag.unwrap_or_default(), vec![0u8; data.len()], 0);
            let mut how: BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO = zeroed();
            (how.cbSize, how.dwInfoVersion) = (size_of_val(&how) as u32, 1);
            (how.pbNonce, how.cbNonce, how.pbTag, how.cbTag) = (nonce.as_mut_ptr(), 12, mark.as_mut_ptr(), 16);
            let run = if tag.is_some() { BCryptDecrypt } else { BCryptEncrypt };
            let done = ok && run(key, data.as_ptr(), data.len() as u32, (&how as *const BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO).cast(), null_mut(), 0, out.as_mut_ptr(), out.len() as u32, &mut n, 0) == 0;
            if !key.is_null() { BCryptDestroyKey(key); }
            BCryptCloseAlgorithmProvider(alg, 0);
            done.then_some((out, mark))
        }
    }
}
/// Lets Windows close or open something for this user only (DPAPI).
fn windows_opens(data: &[u8], close: bool) -> Option<Vec<u8>> {
    unsafe {
        let from = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr().cast_mut() };
        let mut to: CRYPT_INTEGER_BLOB = zeroed();
        let ok = if close { CryptProtectData(&from, null(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut to) } else { CryptUnprotectData(&from, null_mut(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut to) };
        if ok == 0 { return None; }
        let out = std::slice::from_raw_parts(to.pbData, to.cbData as usize).to_vec();
        LocalFree(to.pbData.cast());
        Some(out)
    }
}

// ---- questions ----

/// Windows' own question box with our own button texts. Answers with the number of the button.
pub fn ask(o: &Value) -> Value {
    let text = |k: &str| wide(o[k].as_str().unwrap_or(""));
    let buttons: Vec<Vec<u16>> = o["buttons"].as_array().into_iter().flatten().map(|b| wide(&b.as_str().unwrap_or("").replace('&', "&&"))).collect();
    let cancel = o["cancel"].as_i64().unwrap_or(0);
    unsafe extern "system" fn created(win: HWND, what: u32, _w: WPARAM, _l: LPARAM, _d: isize) -> i32 {
        if what == TDN_CREATED as u32 { SetForegroundWindow(win); }
        0
    }
    unsafe {
        // the box is in the newer comctl32, which a program only gets by asking for it; shell32 carries the request we need
        let mut folder = [0u16; 260];
        GetSystemDirectoryW(folder.as_mut_ptr(), 260);
        let from = wide(&format!("{}\\shell32.dll", String::from_utf16_lossy(&folder).trim_end_matches('\0')));
        let mut want: ACTCTXW = zeroed();
        want.cbSize = size_of::<ACTCTXW>() as u32;
        want.dwFlags = 8; // the next name counts (ACTCTX_FLAG_RESOURCE_NAME_VALID)
        want.lpSource = from.as_ptr();
        want.lpResourceName = 124 as _;
        let (newer, mut was) = (CreateActCtxW(&want), 0);
        ActivateActCtx(newer, &mut was);
        let show = GetProcAddress(LoadLibraryW(wide("comctl32.dll").as_ptr()), c"TaskDialogIndirect".as_ptr().cast());
        let (title, message, detail) = (text("title"), text("message"), text("detail"));
        let list: Vec<TASKDIALOG_BUTTON> = buttons.iter().enumerate().map(|(i, b)| TASKDIALOG_BUTTON { nButtonID: 100 + i as i32, pszButtonText: b.as_ptr() }).collect();
        let mut c: TASKDIALOGCONFIG = zeroed();
        c.cbSize = size_of::<TASKDIALOGCONFIG>() as u32;
        c.dwFlags = TDF_ALLOW_DIALOG_CANCELLATION | TDF_SIZE_TO_CONTENT;
        c.pszWindowTitle = title.as_ptr();
        c.Anonymous1.pszMainIcon = match o["type"].as_str() { Some("warning") => TD_WARNING_ICON, Some("error") => TD_ERROR_ICON, Some("none") => null(), _ => TD_INFORMATION_ICON };
        c.pszMainInstruction = message.as_ptr();
        c.pszContent = detail.as_ptr();
        (c.cButtons, c.pButtons) = (list.len() as u32, list.as_ptr());
        c.nDefaultButton = 100 + o["first"].as_i64().unwrap_or(0) as i32;
        c.pfCallback = Some(created);
        let mut picked = 0;
        // if it cannot be shown, nobody said yes
        if let Some(f) = show { std::mem::transmute::<_, unsafe extern "system" fn(*const TASKDIALOGCONFIG, *mut i32, *mut i32, *mut i32) -> i32>(f)(&c, &mut picked, null_mut(), null_mut()); }
        DeactivateActCtx(0, was);
        ReleaseActCtx(newer);
        json!({ "response": if picked >= 100 { picked as i64 - 100 } else { cancel } })
    }
}

/// A folder or file the user picks; null when they do not.
pub fn choose(o: &Value) -> Value {
    crate::uia::init(); // COM, the way windows want it
    let pick = || -> windows::core::Result<String> {
        unsafe {
            let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            d.SetOptions(d.GetOptions()? | FOS_FORCEFILESYSTEM | if o["folder"] == true { FOS_PICKFOLDERS } else { Default::default() })?;
            let title = wide(o["title"].as_str().unwrap_or(""));
            d.SetTitle(PCWSTR(title.as_ptr()))?;
            let kinds: Vec<[Vec<u16>; 2]> = o["filters"].as_array().into_iter().flatten().map(|f| [0, 1].map(|i| wide(f[i].as_str().unwrap_or("")))).collect();
            let kinds: Vec<COMDLG_FILTERSPEC> = kinds.iter().map(|k| COMDLG_FILTERSPEC { pszName: PCWSTR(k[0].as_ptr()), pszSpec: PCWSTR(k[1].as_ptr()) }).collect();
            if !kinds.is_empty() { d.SetFileTypes(&kinds)?; }
            d.Show(None)?;
            let name = d.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let out = name.to_string().unwrap_or_default();
            CoTaskMemFree(Some(name.0.cast()));
            Ok(out)
        }
    };
    pick().map_or(Value::Null, Value::from)
}

/// Opens a file, folder or web address with the program for it.
pub fn open(what: &str) -> Res<()> {
    crate::uia::init();
    let n = unsafe { ShellExecuteW(null_mut(), null(), wide(what).as_ptr(), null(), null(), SW_SHOWNORMAL) } as isize;
    if n > 32 { Ok(()) } else { Err(match n { 2 | 3 => "it was not found".into(), 31 => "no program is set for it".into(), n => format!("Windows could not open it ({n})") }) }
}

// ---- the clipboard ----

fn clipboard<T>(f: impl FnOnce() -> T) -> Option<T> {
    for _ in 0..10 { // another program may have it for a moment
        if unsafe { OpenClipboard(null_mut()) } != 0 { let r = f(); unsafe { CloseClipboard(); } return Some(r); }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    None
}
const TEXT: u32 = 13; // CF_UNICODETEXT
pub fn read_clipboard() -> String {
    clipboard(|| unsafe {
        let h = GetClipboardData(TEXT);
        let p = if h.is_null() { null_mut() } else { GlobalLock(h) } as *const u16;
        if p.is_null() { return String::new(); }
        let most = GlobalSize(h) / 2;
        let s = std::slice::from_raw_parts(p, most);
        let out = String::from_utf16_lossy(&s[..s.iter().position(|c| *c == 0).unwrap_or(most)]);
        GlobalUnlock(h);
        out
    }).unwrap_or_default()
}
pub fn write_clipboard(text: &str) -> Res<()> {
    let text = wide(text);
    clipboard(|| unsafe {
        EmptyClipboard();
        let h = GlobalAlloc(GMEM_MOVEABLE, text.len() * 2);
        if h.is_null() { return false; }
        std::ptr::copy_nonoverlapping(text.as_ptr(), GlobalLock(h).cast(), text.len());
        GlobalUnlock(h);
        !SetClipboardData(TEXT, h).is_null() || { GlobalFree(h); false }
    }).filter(|ok| *ok).map(|_| ()).ok_or("the clipboard is in use".into())
}

// ---- screens, and the rest ----

pub fn displays() -> Value {
    unsafe extern "system" fn add(m: HMONITOR, _dc: HDC, _r: *mut RECT, to: LPARAM) -> i32 {
        let mut i: MONITORINFO = zeroed();
        i.cbSize = size_of::<MONITORINFO>() as u32;
        let (mut x, mut y) = (96, 96);
        if GetMonitorInfoW(m, &mut i) != 0 {
            GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y);
            let r = |r: RECT| json!({ "x": r.left, "y": r.top, "width": r.right - r.left, "height": r.bottom - r.top });
            (*(to as *mut Vec<Value>)).push(json!({ "id": m as isize, "scale": x as f64 / 96.0, "real": r(i.rcMonitor), "work": r(i.rcWork), "primary": i.dwFlags & MONITORINFOF_PRIMARY != 0 }));
        }
        1
    }
    let mut all: Vec<Value> = vec![];
    unsafe { EnumDisplayMonitors(null_mut(), null(), Some(add), &mut all as *mut Vec<Value> as LPARAM); }
    all.into()
}
/// Seconds since the user last touched the mouse or keyboard.
pub fn idle() -> u32 {
    let mut i = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    unsafe { GetLastInputInfo(&mut i); GetTickCount().wrapping_sub(i.dwTime) / 1000 }
}
pub fn documents() -> Option<String> {
    const DOCUMENTS: GUID = GUID::from_u128(0xfdd39ad0_238f_46af_adb4_6c85480369c7);
    unsafe {
        let mut p = null_mut();
        let ok = SHGetKnownFolderPath(&DOCUMENTS, 0, null_mut(), &mut p) == 0;
        let out = ok.then(|| String::from_utf16_lossy(std::slice::from_raw_parts(p, (0..).take_while(|i| *p.add(*i) != 0).count())));
        windows_sys::Win32::System::Com::CoTaskMemFree(p.cast());
        out
    }
}
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// "Start with Windows". The name is the one Electron gives the installed app, so there is only ever one entry.
pub fn login() -> bool { unsafe { RegGetValueW(HKEY_CURRENT_USER, wide(RUN).as_ptr(), wide("electron.app.Bloop").as_ptr(), RRF_RT_REG_SZ, null_mut(), null_mut(), null_mut()) == 0 } }
pub fn set_login(command: Option<&str>) -> Res<()> {
    let (key, name) = (wide(RUN), wide("electron.app.Bloop"));
    let e = unsafe {
        match command {
            Some(c) => { let c = wide(c); RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_SZ, c.as_ptr().cast(), c.len() as u32 * 2) }
            None => match RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) { ERROR_FILE_NOT_FOUND => 0, e => e },
        }
    };
    if e == 0 { Ok(()) } else { Err(format!("Windows did not allow it ({e})")) }
}
/// Puts one file in the place of another.
pub fn replace(from: &str, to: &str) -> std::io::Result<()> {
    if unsafe { MoveFileExW(wide(from).as_ptr(), wide(to).as_ptr(), MOVEFILE_REPLACE_EXISTING) } != 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_a_secret() {
        let d = std::env::temp_dir().join(format!("bloop-vault-{}", std::process::id()));
        let v = Vault::open(&d).unwrap();
        let locked = v.lock("sk-tést").unwrap();
        assert!(locked.starts_with(b"v10") && locked.len() == 3 + 12 + 8 + 16);
        let again = Vault::open(&d).unwrap(); // the key was saved
        assert_eq!(again.unlock(&locked).unwrap(), "sk-tést");
        let mut changed = locked.clone();
        changed[16] ^= 1;
        assert!(again.unlock(&changed).is_none() && again.unlock(b"v10short").is_none());
        fs::write(d.join("Local State"), "{broken").unwrap();
        assert!(Vault::open(&d).is_none(), "never writes over a file it cannot read");
        fs::remove_dir_all(d).unwrap();
    }

    /// Made by Electron for this Windows user: BLOOP_VAULT=<folder with ud/Local State and out.json>. Leaves back.txt for the other way.
    #[test]
    #[ignore]
    fn reads_what_electron_wrote() {
        let d = std::path::PathBuf::from(std::env::var("BLOOP_VAULT").unwrap());
        let v = Vault::open(&d.join("ud")).unwrap();
        let all: Value = serde_json::from_slice(&fs::read(d.join("out.json")).unwrap()).unwrap();
        for (text, locked) in all.as_object().unwrap().iter().filter(|x| x.0 != "sync") { assert_eq!(&v.unlock(&unb64(locked.as_str().unwrap())).unwrap(), text); }
        fs::write(d.join("back.txt"), b64(&v.lock("from Rust é").unwrap())).unwrap();
    }

    #[test]
    fn knows_the_clock_changes() {
        // whatever the time zone: half a year apart the distance differs by an hour or not at all
        let (winter, summer) = (offset(1_768_478_400_000.0), offset(1_784_116_800_000.0));
        assert!([0, 30, 60].contains(&(winter - summer).abs()) && winter.abs() <= 14 * 60, "{winter} {summer}");
        assert!(clock(14, 5).contains("05"));
    }
}
