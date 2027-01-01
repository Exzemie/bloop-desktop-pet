//! Makes the chat (chat.rs) readable and usable with a screen reader, through UI Automation. Everything is one flat list: the
//! status, the buttons on top, each message or setting, and Send; Windows adds the text boxes. Windows asks on our own thread.
//! shortcut: a message is read as a whole; add a text pattern if someone needs to move through it by word.
#![allow(non_upper_case_globals)] // Windows' own names
use crate::chat::{self, Kind, Part};
use std::{cell::RefCell, ffi::c_void};
use windows::{
    core::{implement, Error, IUnknown, IUnknownImpl, Interface, Result, BOOL, BSTR, PCWSTR},
    Win32::{
        Foundation::{E_INVALIDARG, HWND, LPARAM, WPARAM},
        System::{Com::{CoInitializeEx, COINIT_APARTMENTTHREADED, SAFEARRAY}, Ole::{SafeArrayCreateVector, SafeArrayPutElement}, Variant::{VARIANT, VT_I4}},
        UI::Accessibility::*,
    },
};

/// Something to tell the screen reader once `Chat` is free, because it asks back at once.
pub enum News { Focus, Changed(Part), Say(String) }
thread_local! { static NEWS: RefCell<Vec<News>> = const { RefCell::new(vec![]) }; }

/// Lets Windows hand its questions to the thread that has the window.
pub fn init() { unsafe { let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED); } }
pub fn listening() -> bool { unsafe { UiaClientsAreListening().as_bool() } }
pub fn queue(n: News) { NEWS.with_borrow_mut(|l| l.push(n)); }

fn hwnd(win: isize) -> HWND { HWND(win as *mut c_void) }
fn root(win: isize) -> IRawElementProviderFragmentRoot { Root { win }.into() }
fn thing(win: isize, part: Part) -> IRawElementProviderFragment { Thing { win, part }.into() }
/// Windows' word for "there is none".
fn none<T>() -> Result<T> { Err(Error::empty()) }
fn gone() -> Error { Error::from_hresult(windows::core::HRESULT(UIA_E_ELEMENTNOTAVAILABLE as i32)) }

/// The answer to WM_GETOBJECT, when it is one of ours to answer.
pub fn answer(win: isize, w: usize, l: isize) -> Option<isize> {
    if l as i32 != UiaRootObjectId { return None; }
    let me: IRawElementProviderSimple = root(win).cast().ok()?;
    Some(unsafe { UiaReturnRawElementProvider(hwnd(win), WPARAM(w), LPARAM(l), &me) }.0)
}
/// The window is about to go.
pub fn leave(win: isize) { unsafe { UiaReturnRawElementProvider(hwnd(win), WPARAM(0), LPARAM(0), None); } }

pub fn tell(win: isize) {
    for n in NEWS.take() {
        let _ = (|| -> Result<()> { unsafe {
            match n {
                News::Focus => if let Some(p) = chat::with(|c| c.focused()).flatten() { UiaRaiseAutomationEvent(&thing(win, p).cast::<IRawElementProviderSimple>()?, UIA_AutomationFocusChangedEventId)?; },
                News::Changed(p) => {
                    let (id, v) = match about(p)?.kind {
                        Kind::Switch(on) => (UIA_ToggleToggleStatePropertyId, VARIANT::from(on as i32)),
                        Kind::Range { now, .. } => (UIA_RangeValueValuePropertyId, VARIANT::from(now)),
                        Kind::Choice(v) | Kind::Color(v) => (UIA_ValueValuePropertyId, VARIANT::from(BSTR::from(v))),
                        _ => return Ok(()),
                    };
                    UiaRaiseAutomationPropertyChangedEvent(&thing(win, p).cast::<IRawElementProviderSimple>()?, id, &VARIANT::default(), &v)?;
                }
                News::Say(s) => UiaRaiseNotificationEvent(&root(win).cast::<IRawElementProviderSimple>()?, NotificationKind_Other, NotificationProcessing_MostRecent, &BSTR::from(s), &BSTR::from("bloop"))?,
            }
            Ok(())
        } })();
    }
}

fn about(p: Part) -> Result<chat::About> { chat::with(|c| c.about(p)).flatten().ok_or_else(gone) }
fn parts() -> Vec<Part> { chat::with(|c| c.parts()).unwrap_or_default() }

#[implement(IRawElementProviderSimple, IRawElementProviderFragment, IRawElementProviderFragmentRoot)]
struct Root { win: isize }

impl IRawElementProviderSimple_Impl for Root_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> { Ok(ProviderOptions_ServerSideProvider | ProviderOptions_UseComThreading) }
    fn GetPatternProvider(&self, _: UIA_PATTERN_ID) -> Result<IUnknown> { none() }
    fn GetPropertyValue(&self, id: UIA_PROPERTY_ID) -> Result<VARIANT> {
        Ok(match id { UIA_NamePropertyId => "Bloop chat".into(), UIA_ControlTypePropertyId => UIA_PaneControlTypeId.0.into(), _ => VARIANT::default() })
    }
    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> { unsafe { UiaHostProviderFromHwnd(hwnd(self.win)) } }
}
impl IRawElementProviderFragment_Impl for Root_Impl {
    fn Navigate(&self, to: NavigateDirection) -> Result<IRawElementProviderFragment> {
        let all = parts();
        let p = if to == NavigateDirection_FirstChild { all.first() } else if to == NavigateDirection_LastChild { all.last() } else { None };
        p.map_or_else(none, |p| Ok(thing(self.win, *p)))
    }
    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> { none() } // the window's own
    fn BoundingRectangle(&self) -> Result<UiaRect> { Ok(UiaRect::default()) } // the window's own
    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> { none() }
    fn SetFocus(&self) -> Result<()> { Ok(()) }
    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> { Ok(root(self.win)) }
}
impl IRawElementProviderFragmentRoot_Impl for Root_Impl {
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
        chat::with(|c| c.part_at(x as i32, y as i32)).flatten().map_or_else(none, |p| Ok(thing(self.win, p)))
    }
    fn GetFocus(&self) -> Result<IRawElementProviderFragment> { chat::with(|c| c.focused()).flatten().map_or_else(none, |p| Ok(thing(self.win, p))) }
}

#[implement(IRawElementProviderSimple, IRawElementProviderFragment, IInvokeProvider, IToggleProvider, IValueProvider, IRangeValueProvider, IExpandCollapseProvider, IScrollItemProvider)]
struct Thing { win: isize, part: Part }

impl Thing {
    fn about(&self) -> Result<chat::About> { about(self.part) }
    /// Presses it, once Windows has its answer: a menu may open.
    fn press(&self) -> Result<()> { self.about()?; chat::with(|c| c.press_later(self.part)).ok_or_else(gone) }
    fn set(&self, v: String) -> Result<()> { if chat::with(|c| c.set(self.part, &v)).ok_or_else(gone)? { Ok(()) } else { Err(E_INVALIDARG.into()) } }
    fn range(&self) -> Result<(f64, f64, f64, f64)> { match self.about()?.kind { Kind::Range { now, min, max, step } => Ok((now, min, max, step)), _ => Err(gone()) } }
}
impl IRawElementProviderSimple_Impl for Thing_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> { Ok(ProviderOptions_ServerSideProvider | ProviderOptions_UseComThreading) }
    fn GetPatternProvider(&self, id: UIA_PATTERN_ID) -> Result<IUnknown> {
        let fits = match self.about()?.kind {
            _ if id == UIA_ScrollItemPatternId => !matches!(self.part, Part::Status | Part::Own(_)),
            Kind::Text | Kind::Heading => false,
            Kind::Button => id == UIA_InvokePatternId,
            Kind::Switch(_) => id == UIA_TogglePatternId,
            Kind::Choice(_) => id == UIA_ExpandCollapsePatternId || id == UIA_ValuePatternId,
            Kind::Color(_) => id == UIA_InvokePatternId || id == UIA_ValuePatternId,
            Kind::Field { .. } => id == UIA_ValuePatternId,
            Kind::Range { .. } => id == UIA_RangeValuePatternId,
        };
        if fits { Ok(self.to_interface::<IRawElementProviderSimple>().cast()?) } else { none() }
    }
    fn GetPropertyValue(&self, id: UIA_PROPERTY_ID) -> Result<VARIANT> {
        let a = self.about()?;
        let control = !matches!(a.kind, Kind::Text | Kind::Heading);
        Ok(match id {
            UIA_NamePropertyId => BSTR::from(a.name).into(),
            UIA_ControlTypePropertyId => match a.kind {
                Kind::Text | Kind::Heading => UIA_TextControlTypeId, Kind::Button | Kind::Color(_) => UIA_ButtonControlTypeId, Kind::Switch(_) => UIA_CheckBoxControlTypeId,
                Kind::Choice(_) => UIA_ComboBoxControlTypeId, Kind::Field { .. } => UIA_EditControlTypeId, Kind::Range { .. } => UIA_SliderControlTypeId,
            }.0.into(),
            UIA_HeadingLevelPropertyId => (if matches!(a.kind, Kind::Heading) { HeadingLevel2 } else { HeadingLevel_None }).0.into(),
            UIA_IsKeyboardFocusablePropertyId => control.into(),
            UIA_HasKeyboardFocusPropertyId => (chat::with(|c| c.focused()).flatten() == Some(self.part)).into(),
            UIA_IsPasswordPropertyId => matches!(a.kind, Kind::Field { secret: true, .. }).into(),
            UIA_IsOffscreenPropertyId => (!a.seen).into(),
            UIA_IsEnabledPropertyId | UIA_IsControlElementPropertyId | UIA_IsContentElementPropertyId => true.into(),
            _ => VARIANT::default(),
        })
    }
    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> { none() }
}
impl IRawElementProviderFragment_Impl for Thing_Impl {
    fn Navigate(&self, to: NavigateDirection) -> Result<IRawElementProviderFragment> {
        if to == NavigateDirection_Parent { return root(self.win).cast(); }
        let all = parts();
        let at = all.iter().position(|p| *p == self.part).ok_or_else(gone)?;
        let next = if to == NavigateDirection_NextSibling { all.get(at + 1) } else if to == NavigateDirection_PreviousSibling { at.checked_sub(1).and_then(|i| all.get(i)) } else { None };
        next.map_or_else(none, |p| Ok(thing(self.win, *p)))
    }
    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        let (kind, id, n) = match self.part { Part::Status => (0, 0, 0), Part::Own(i) => (1, i, 0), Part::Row(i) => (2, i, 0), Part::Hit(i, n) => (3, i, n as i32) };
        unsafe {
            let a = SafeArrayCreateVector(VT_I4, 0, 5);
            for (i, v) in [UiaAppendRuntimeId as i32, kind, id as i32, (id >> 32) as i32, n].iter().enumerate() { SafeArrayPutElement(a, &(i as i32), (v as *const i32).cast())?; }
            Ok(a)
        }
    }
    fn BoundingRectangle(&self) -> Result<UiaRect> { let r = self.about()?.on_screen; Ok(UiaRect { left: r[0], top: r[1], width: r[2], height: r[3] }) }
    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> { none() }
    fn SetFocus(&self) -> Result<()> { chat::with(|c| c.go_to(self.part)).ok_or_else(gone) }
    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> { Ok(root(self.win)) }
}
impl IInvokeProvider_Impl for Thing_Impl { fn Invoke(&self) -> Result<()> { self.press() } }
impl IToggleProvider_Impl for Thing_Impl {
    fn Toggle(&self) -> Result<()> { self.press() }
    fn ToggleState(&self) -> Result<ToggleState> { Ok(if matches!(self.about()?.kind, Kind::Switch(true)) { ToggleState_On } else { ToggleState_Off }) }
}
impl IValueProvider_Impl for Thing_Impl {
    fn SetValue(&self, v: &PCWSTR) -> Result<()> { let v = unsafe { v.to_string() }.map_err(|_| Error::from(E_INVALIDARG))?; self.set(v) }
    fn Value(&self) -> Result<BSTR> { Ok(match self.about()?.kind { Kind::Choice(v) | Kind::Color(v) | Kind::Field { value: v, secret: false } => v.into(), _ => BSTR::new() }) } // never a password
    fn IsReadOnly(&self) -> Result<BOOL> { Ok(false.into()) }
}
impl IRangeValueProvider_Impl for Thing_Impl {
    fn SetValue(&self, v: f64) -> Result<()> { let (_, min, max, _) = self.range()?; if (min..=max).contains(&v) { self.set(v.to_string()) } else { Err(E_INVALIDARG.into()) } }
    fn Value(&self) -> Result<f64> { Ok(self.range()?.0) }
    fn IsReadOnly(&self) -> Result<BOOL> { Ok(false.into()) }
    fn Maximum(&self) -> Result<f64> { Ok(self.range()?.2) }
    fn Minimum(&self) -> Result<f64> { Ok(self.range()?.1) }
    fn LargeChange(&self) -> Result<f64> { Ok(self.range()?.3) }
    fn SmallChange(&self) -> Result<f64> { Ok(self.range()?.3) }
}
impl IExpandCollapseProvider_Impl for Thing_Impl {
    fn Expand(&self) -> Result<()> { self.press() }
    fn Collapse(&self) -> Result<()> { Ok(()) }
    fn ExpandCollapseState(&self) -> Result<ExpandCollapseState> { Ok(ExpandCollapseState_Collapsed) } // the open list is a menu, which Windows reads itself
}
impl IScrollItemProvider_Impl for Thing_Impl { fn ScrollIntoView(&self) -> Result<()> { chat::with(|c| c.bring(self.part)).ok_or_else(gone) } }

#[cfg(test)]
mod tests {
    use super::*;
    use crate::talk::Line;
    use serde_json::json;
    use std::{io::{BufRead, BufReader}, rc::Rc, sync::mpsc::channel, thread::{sleep, spawn}, time::Duration};
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL, COINIT_MULTITHREADED};
    use windows_sys::Win32::{Foundation::POINT, UI::WindowsAndMessaging::*};

    static SHOW: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(vec![]);
    static SHOWN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    unsafe extern "system" fn give(_: windows_sys::Win32::Foundation::HWND, _: u32, _: usize, _: u32) {
        if let Some(v) = SHOW.lock().unwrap().pop() { chat::with(|c| c.show(&serde_json::from_str(&v).unwrap())); SHOWN.store(true, std::sync::atomic::Ordering::SeqCst); }
    }
    fn chat_shows() -> bool { SHOWN.load(std::sync::atomic::Ordering::SeqCst) }

    /// Reads and uses a real chat window the way a screen reader does.
    #[test]
    #[ignore] // shows a window and takes the keyboard for a moment, so it runs alone
    fn a_screen_reader_can_use_the_chat() {
        let (tx, rx) = channel();
        spawn(move || unsafe {
            let line = Rc::new(Line::open().unwrap());
            let name = line.name.clone();
            assert!(chat::Chat::open((POINT { x: 700, y: 900 }, 800, 100.0), (400.0, 700.0), 1.0, line, false));
            SetTimer(std::ptr::null_mut(), 0, 20, Some(give));
            chat::with(|c| c.show(&json!({ "open": true, "head": { "status": "Ready", "dot": "on", "models": ["a", "b"], "model": "a" }, "hint": "Message",
                "msgs": { "order": [1, 2], "set": [{ "i": 1, "t": "div", "c": "msg user", "k": ["hi"] }, { "i": 2, "t": "div", "c": "msg pet", "k": [
                    { "i": 3, "t": "div", "c": "md-p", "k": ["Hello ", { "i": 4, "t": "b", "k": ["there"] }] },
                    { "i": 5, "t": "div", "c": "md-pre", "k": [{ "i": 6, "t": "div", "k": [{ "i": 7, "t": "span", "k": ["js"] }, { "i": 8, "t": "button", "k": ["Copy"] }] }, { "i": 9, "t": "pre", "k": ["let a;"] }] }] }] } }))).unwrap();
            tx.send((chat::with(|c| c.win as isize).unwrap(), name)).unwrap();
            let mut m = std::mem::zeroed();
            while GetMessageW(&mut m, std::ptr::null_mut(), 0, 0) > 0 { TranslateMessage(&m); DispatchMessageW(&m); }
        });
        let (win, pipe) = rx.recv().unwrap();
        let mut told = BufReader::new(std::fs::File::open(pipe).unwrap()).lines().map_while(std::result::Result::ok);
        let mut hear = |what: &str| told.find(|l| !l.contains("focus")).filter(|l| l.contains(what)).unwrap_or_else(|| panic!("did not hear {what}"));
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).unwrap();
            let ui: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_ALL).unwrap();
            let me = ui.ElementFromHandle(hwnd(win)).unwrap();
            let all = || { let l = me.FindAll(TreeScope_Children, &ui.CreateTrueCondition().unwrap()).unwrap(); (0..l.Length().unwrap()).map(|i| l.GetElement(i).unwrap()).collect::<Vec<_>>() };
            let names = || all().iter().map(|e| e.CurrentName().unwrap().to_string()).collect::<Vec<_>>();
            let find = |name: &str, kind: UIA_CONTROLTYPE_ID| all().into_iter().find(|e| e.CurrentName().unwrap() == name && e.CurrentControlType().unwrap() == kind).unwrap_or_else(|| panic!("{name} is not in {:?}", names()));
            let n = names();
            for want in ["Chat. Ready", "AI model", "Settings", "Close chat", "You: hi", "Bloop: Hello there\njs\nlet a;", "Copy", "Send", "Message"] { assert!(n.iter().any(|x| x == want), "{want} is not in {n:?}"); }
            find("Message", UIA_EditControlTypeId);
            let at = find("Copy", UIA_ButtonControlTypeId).CurrentBoundingRectangle().unwrap();
            let there = ui.ElementFromPoint(windows::Win32::Foundation::POINT { x: (at.left + at.right) / 2, y: (at.top + at.bottom) / 2 }).unwrap();
            assert_eq!(there.CurrentName().unwrap(), "Copy");
            there.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId).unwrap().Invoke().unwrap();
            hear("\"i\":8");

            // the settings: a switch, a slider, a choice, a password
            find("Settings", UIA_ButtonControlTypeId).GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId).unwrap().Invoke().unwrap();
            hear("gear");
            let row = |i: u64, label: &str, c: serde_json::Value| json!({ "i": i, "t": "div", "c": "set-row", "k": [{ "i": i + 1, "t": "label", "k": [label] }, c] });
            let show = json!({ "settings": true, "rows": { "order": [20, 30, 40, 50, 60], "set": [
                { "i": 20, "t": "div", "c": "set-sec", "k": ["Behavior"] },
                row(30, "Wander around", json!({ "i": 32, "t": "button", "c": "switch on" })),
                row(40, "Size", json!({ "i": 42, "t": "input", "type": "range", "min": 0.5, "max": 2, "step": 0.05, "v": "1" })),
                row(50, "Theme", json!({ "i": 52, "t": "select", "o": [["classic", "Classic"], ["paper", "Paper"]], "v": "classic" })),
                row(60, "Key", json!({ "i": 62, "t": "input", "type": "password", "v": "sk-secret" }))] } }).to_string();
            SHOW.lock().unwrap().push(show);
            for _ in 0..100 { if chat_shows() { break; } sleep(Duration::from_millis(20)); }
            let switch = find("Wander around", UIA_CheckBoxControlTypeId);
            let toggle = switch.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId).unwrap();
            assert_eq!(toggle.CurrentToggleState().unwrap(), ToggleState_On);
            toggle.Toggle().unwrap();
            hear("\"i\":32");
            let size = find("Size", UIA_SliderControlTypeId).GetCurrentPatternAs::<IUIAutomationRangeValuePattern>(UIA_RangeValuePatternId).unwrap();
            assert_eq!((size.CurrentValue().unwrap(), size.CurrentMaximum().unwrap()), (1.0, 2.0));
            size.SetValue(1.5).unwrap();
            hear("\"v\":\"1.50\"");
            let theme = find("Theme", UIA_ComboBoxControlTypeId).GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId).unwrap();
            assert_eq!(theme.CurrentValue().unwrap(), "Classic");
            theme.SetValue(&BSTR::from("Paper")).unwrap();
            hear("paper");
            assert!(theme.SetValue(&BSTR::from("Plaid")).is_err());
            let key = find("Key", UIA_EditControlTypeId);
            assert!(key.CurrentIsPassword().unwrap().as_bool());
            assert_eq!(key.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId).unwrap().CurrentValue().unwrap(), "", "never read out");
            // a heading, and the focus
            let head = find("Behavior", UIA_TextControlTypeId);
            assert_eq!(i32::try_from(&head.GetCurrentPropertyValue(UIA_HeadingLevelPropertyId).unwrap()).unwrap(), HeadingLevel2.0);
            switch.SetFocus().unwrap();
            sleep(Duration::from_millis(200));
            assert!(switch.CurrentHasKeyboardFocus().unwrap().as_bool());
            // editing the key opens Windows' own text box, which has the right name
            key.SetFocus().unwrap();
            sleep(Duration::from_millis(300));
            assert_eq!(ui.GetFocusedElement().unwrap().CurrentName().unwrap(), "Key");
        }
    }
}
