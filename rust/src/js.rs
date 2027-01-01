//! The chat's brain: `bloop-pet.exe --brain --companion=chat ...`. Runs the app's own JavaScript (main.js and what it loads: the
//! AI, its tools and rules, computer control, commands and settings) in QuickJS, a small engine, so that Electron is not needed for
//! a chat. It is a program of its own, started and left like today's app was: the same lines on stdout, the same pipes, and all
//! its memory is free again when it goes. js/host.js gives the scripts what they know from Node and Electron; the work is here.
use crate::{find_app, hands::{b64, unb64}, http, sys, talk::Line};
use rquickjs::{context::EvalOptions, Context, Ctx, Function, Object, Runtime, TypedArray, Value as Js};
use serde_json::{json, Value};
use std::{
    cell::{Cell, RefCell}, collections::HashMap, env, fs, io::{self, BufRead, BufReader, Read, Write}, mem::zeroed, os::windows::{io::{AsHandle, AsRawHandle}, process::CommandExt},
    path::{Path, PathBuf}, process::{Command, Stdio}, ptr::null_mut, rc::Rc, sync::{mpsc::{channel, RecvTimeoutError, Sender}, OnceLock}, thread::spawn, time::{Duration, Instant, UNIX_EPOCH},
};
use windows_sys::Win32::{Foundation::WPARAM, System::Threading::{GetCurrentThreadId, TerminateProcess, CREATE_NO_WINDOW}, UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*}};

macro_rules! scripts { ($($n:literal)*) => { &[$(($n, include_str!(concat!("../../", $n)))),*] } }
/// The app's own files, inside this program.
const FILES: &[(&str, &str)] = scripts!("main.js" "headless.js" "page.js" "agent.js" "agentwatch.js" "control.js" "instant.js" "mcp.js" "media.js" "memory.js" "pointer.js" "providers.js"
    "schedule.js" "talk.js" "updater.js" "perches.js" "sound.js" "md.js" "fx.js" "smooth.js" "cat.js" "renderer.js" "preload.js" "index.html" "style.css" "package.json");

enum Data { None, Text(String), Bytes(Vec<u8>) }
type News = (u32, &'static str, Data);
/// Something that is running: takes what js/host.js tells it.
type Running = Box<dyn Fn(&Value, Vec<u8>)>;

fn arg(name: &str) -> Option<String> { env::args().find_map(|a| a.strip_prefix(&format!("--{name}=")).map(String::from)) }
pub fn profile() -> PathBuf { arg("user-data-dir").map_or_else(|| PathBuf::from(env::var_os("APPDATA").unwrap_or_default()).join("bloop-desktop-pet"), PathBuf::from) }

pub fn run() {
    unsafe { windows_sys::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows_sys::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2); }
    // scripts can go deep (a long answer, a big settings page): room for it, used only when needed
    let code = std::thread::Builder::new().stack_size(16 << 20).spawn(|| live(None)).map(|t| t.join().unwrap_or(1)).unwrap_or(1);
    std::process::exit(code);
}

/// Runs the app until it quits. `test`: runs this instead of main.js, and ends when nothing is left to wait for.
fn live(test: Option<&str>) -> i32 {
    let Ok(rt) = Runtime::new() else { return 1 };
    rt.set_max_stack_size(8 << 20);
    let Ok(cx) = Context::full(&rt) else { return 1 };
    let (tx, rx) = channel::<News>();
    let quit = Rc::new(Cell::new(None));
    let running: Rc<RefCell<HashMap<u32, Running>>> = Rc::default();
    let log = |e: &str| eprintln!("{e}");
    let caught = |cx: &Ctx| {
        let e = cx.catch();
        log(&e.as_exception().map_or_else(|| format!("{e:?}"), |x| format!("{}\n{}", x.message().unwrap_or_default(), x.stack().unwrap_or_default())));
    };
    let jobs = |cx: &Ctx| while let Err(e) = cx.drain_jobs() { drop(e); log("an error in a job"); };
    let ready = cx.with(|cx| -> rquickjs::Result<()> {
        let g = cx.globals();
        let started = Instant::now();
        g.set("__now", Function::new(cx.clone(), move || started.elapsed().as_secs_f64() * 1000.0)?)?;
        g.set("__log", Function::new(cx.clone(), |s: String| eprintln!("{s}"))?)?;
        g.set("__out", Function::new(cx.clone(), |s: String| { let mut o = io::stdout().lock(); let _ = o.write_all(s.as_bytes()).and_then(|_| o.flush()); })?)?;
        let q = quit.clone();
        g.set("__quit", Function::new(cx.clone(), move |c: i32| q.set(Some(c)))?)?;
        g.set("__eval", Function::new(cx.clone(), run_script)?)?;
        g.set("__utf8", Function::new(cx.clone(), to_utf8)?)?;
        g.set("__text", Function::new(cx.clone(), |b: TypedArray<u8>| String::from_utf8_lossy(bytes(&b)).into_owned())?)?;
        g.set("__b64", Function::new(cx.clone(), |b: TypedArray<u8>| b64(bytes(&b)))?)?;
        g.set("__unb64", Function::new(cx.clone(), from_b64)?)?;
        g.set("__call", Function::new(cx.clone(), |name: String, args: String| {
            let a: Vec<Value> = serde_json::from_str(&args).unwrap_or_default();
            match answer(&name, &a) { Ok(v) => json!({ "ok": v }), Err((e, code)) => json!({ "error": e, "code": code }) }.to_string()
        })?)?;
        let (last, all) = (Cell::new(0), running.clone());
        g.set("__start", Function::new(cx.clone(), move |name: String, args: String, body: rquickjs::function::Opt<Js>| {
            last.set(last.get() + 1);
            let id = last.get();
            let a: Vec<Value> = serde_json::from_str(&args).unwrap_or_default();
            let r = begin(&name, a, body.0.and_then(|b| TypedArray::<u8>::from_value(b).ok()).map_or(vec![], |b| bytes(&b).to_vec()), id, tx.clone());
            all.borrow_mut().insert(id, r);
            id
        })?)?;
        let all = running.clone();
        g.set("__tell", Function::new(cx.clone(), move |id: u32, what: String, body: rquickjs::function::Opt<Js>| {
            if let Some(r) = all.borrow().get(&id) { r(&serde_json::from_str(&what).unwrap_or(Value::Null), body.0.and_then(|b| TypedArray::<u8>::from_value(b).ok()).map_or(vec![], |b| bytes(&b).to_vec())); }
        })?)?;
        let files = Object::new(cx.clone())?;
        for (n, text) in FILES { files.set(*n, *text)?; }
        let host: Function = eval(&cx, include_str!("../js/host.js").into(), "host.js".into())?.get()?;
        let require: Function = host.call((g.clone(), files))?;
        match test { Some(t) => { g.set("require", require)?; eval(&cx, t.into(), "test".into())?; } None => { require.call::<_, Js>(("./main.js",))?; } }
        Ok(())
    });
    if ready.is_err() { cx.with(|cx| caught(&cx)); return 1; }
    loop {
        let wait = cx.with(|cx| {
            jobs(&cx);
            let ms = cx.globals().get::<_, Function>("__tick").and_then(|f| f.call::<_, f64>(())).unwrap_or_else(|_| { caught(&cx); 50.0 });
            jobs(&cx);
            ms
        });
        if let Some(c) = quit.get() { return c; }
        if test.is_some() && wait >= 3_600_000.0 && running.borrow().is_empty() { return 0; }
        let first = match rx.recv_timeout(Duration::from_secs_f64(wait.ceil() / 1000.0)) { Ok(n) => n, Err(RecvTimeoutError::Timeout) => continue, Err(_) => return 1 };
        cx.with(|cx| {
            for (id, kind, data) in std::iter::once(first).chain(rx.try_iter().take(200)) {
                if matches!(kind, "end" | "fail" | "exit" | "done") { running.borrow_mut().remove(&id); }
                let data = match data { Data::None => Js::new_undefined(cx.clone()), Data::Text(t) => match rquickjs::String::from_str(cx.clone(), &t) { Ok(s) => s.into_value(), Err(_) => continue }, Data::Bytes(b) => match rquickjs::ArrayBuffer::new(cx.clone(), b) { Ok(b) => b.into_value(), Err(_) => continue } };
                if cx.globals().get::<_, Function>("__event").and_then(|f| f.call::<_, ()>((id, kind, data))).is_err() { caught(&cx); }
                jobs(&cx); // what waited for this goes on before the next thing happens
                if quit.get().is_some() { return; }
            }
        });
    }
}

fn run_script<'js>(cx: Ctx<'js>, code: String, name: String) -> rquickjs::Result<Js<'js>> { eval(&cx, code, name) }
fn to_utf8<'js>(cx: Ctx<'js>, s: String) -> rquickjs::Result<rquickjs::ArrayBuffer<'js>> { rquickjs::ArrayBuffer::new(cx, s.into_bytes()) }
fn from_b64<'js>(cx: Ctx<'js>, s: String) -> rquickjs::Result<rquickjs::ArrayBuffer<'js>> { rquickjs::ArrayBuffer::new(cx, unb64(&s)) }
fn eval<'js>(cx: &Ctx<'js>, code: String, name: String) -> rquickjs::Result<Js<'js>> {
    let mut o = EvalOptions::default();
    (o.strict, o.filename) = (false, Some(name));
    cx.eval_with_options(code, o)
}
fn bytes<'a>(b: &'a TypedArray<'_, u8>) -> &'a [u8] { b.as_raw().map_or(&[], |p| unsafe { p.as_ref() }) }

// ---- answered at once ----

type Answer = Result<Value, (String, String)>;
fn plain(e: String) -> (String, String) { (e, String::new()) }
fn file_error(e: io::Error) -> (String, String) {
    use io::ErrorKind::*;
    let code = match e.kind() { NotFound => "ENOENT", AlreadyExists => "EEXIST", PermissionDenied => "EACCES", DirectoryNotEmpty => "ENOTEMPTY", NotADirectory => "ENOTDIR", IsADirectory => "EISDIR", _ => "EIO" };
    (format!("{code}: {e}"), code.into())
}
fn about(m: &fs::Metadata) -> Value {
    let t = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0.0, |d| d.as_secs_f64() * 1000.0);
    // a junction is a link too, though Windows calls it something else
    let link = m.file_type().is_symlink() || std::os::windows::fs::MetadataExt::file_attributes(m) & 0x400 != 0 && m.is_dir();
    json!({ "size": m.len(), "time": t, "dir": m.is_dir() && !link, "file": m.is_file(), "link": link })
}
fn with_name(mut v: Value, name: &str) -> Value { v["name"] = name.into(); v }

fn answer(name: &str, a: &[Value]) -> Answer {
    let s = |i: usize| a.get(i).and_then(Value::as_str).unwrap_or("");
    let n = |i: usize| a.get(i).and_then(Value::as_f64).unwrap_or(0.0);
    let io = |r: io::Result<Value>| r.map_err(file_error);
    let done = |r: io::Result<()>| r.map(|_| Value::Null).map_err(file_error);
    static VAULT: OnceLock<Option<sys::Vault>> = OnceLock::new();
    let vault = || VAULT.get_or_init(|| sys::Vault::open(&profile())).as_ref();
    Ok(match name {
        "read" => return io(fs::read(s(0)).map(|b| String::from_utf8_lossy(&b).into())),
        "readBytes" => return io(fs::read(s(0)).map(|b| b64(&b).into())),
        "write" => {
            let mut o = fs::OpenOptions::new();
            match s(2) { "a" => o.append(true).create(true), "wx" => o.write(true).create_new(true), _ => o.write(true).create(true).truncate(true) };
            return done(o.open(s(0)).and_then(|mut f| f.write_all(s(1).as_bytes())));
        }
        "exists" => Path::new(s(0)).exists().into(),
        "stat" => return io(if a.get(1) == Some(&true.into()) { fs::metadata(s(0)).map(|m| { let mut v = about(&m); v["link"] = false.into(); v["dir"] = m.is_dir().into(); v }) } else { fs::symlink_metadata(s(0)).map(|m| about(&m)) }),
        "list" => return io(fs::read_dir(s(0)).map(|d| d.flatten().filter_map(|e| Some(with_name(about(&e.metadata().ok()?), &e.file_name().to_string_lossy()))).collect())),
        "mkdir" => return done(fs::create_dir_all(s(0))),
        "unlink" => return done(fs::remove_file(s(0))),
        "remove" => return done(fs::symlink_metadata(s(0)).and_then(|m| if m.is_dir() { fs::remove_dir_all(s(0)) } else { fs::remove_file(s(0)) })),
        "rename" => return done(sys::replace(s(0), s(1))),
        "copy" => return done(fs::copy(s(0), s(1)).map(|_| ())),
        "cwd" => env::current_dir().unwrap_or_default().to_string_lossy().into(),
        "env" => env::vars_os().map(|(k, v)| (k.to_string_lossy().into_owned(), Value::from(v.to_string_lossy()))).collect::<serde_json::Map<_, _>>().into(),
        "argv" => env::args().collect::<Vec<_>>().into(),
        "exe" => env::current_exe().unwrap_or_default().to_string_lossy().into(),
        "pid" => std::process::id().into(),
        "uuid" => { let r = || { use std::hash::{BuildHasher, Hasher}; std::hash::RandomState::new().build_hasher().finish() }; let (a, b) = (r(), r()); format!("{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}", a >> 32, a >> 16 & 0xffff, a & 0xfff, b >> 48 & 0x3fff | 0x8000, b & 0xffff_ffff_ffff).into() }
        "offset" => sys::offset(n(0)).into(),
        "clock" => sys::clock(n(0) as u16, n(1) as u16).into(),
        "url" => {
            let base = a.get(1).and_then(Value::as_str).and_then(|b| url::Url::parse(b).ok());
            let u = url::Url::options().base_url(base.as_ref()).parse(s(0)).map_err(|_| ("Invalid URL".to_string(), "ERR_INVALID_URL".to_string()))?;
            let port = u.port().map_or(String::new(), |p| p.to_string());
            let host = u.host_str().unwrap_or("");
            json!({ "href": u.as_str(), "protocol": format!("{}:", u.scheme()), "hostname": host, "host": if port.is_empty() { host.into() } else { format!("{host}:{port}") }, "port": port, "origin": u.origin().ascii_serialization(),
                "pathname": u.path(), "search": u.query().filter(|q| !q.is_empty()).map_or(String::new(), |q| format!("?{q}")), "hash": u.fragment().map_or(String::new(), |f| format!("#{f}")), "username": u.username(), "password": u.password().unwrap_or("") })
        }
        "query" => url::Url::parse(s(0)).map_or(json!([]), |u| u.query_pairs().map(|(k, v)| json!([k, v])).collect()),
        "packaged" => find_app().is_some_and(|a| a.folder.is_none()).into(),
        "appFolder" => find_app().map_or(String::new(), |a| a.folder.unwrap_or(a.exe).to_string_lossy().into_owned()).into(),
        "folder" => match s(0) { "documents" => sys::documents().ok_or_else(|| plain("no documents folder".into()))?.into(), _ => profile().to_string_lossy().into() },
        "displays" => sys::displays(),
        "cursor" => { let p = crate::cursor_pos(); json!({ "x": p.x, "y": p.y }) }
        "idle" => sys::idle().into(),
        "clipboard" => sys::read_clipboard().into(),
        "setClipboard" => sys::write_clipboard(s(0)).map(|_| Value::Null).map_err(plain)?,
        "login" => sys::login().into(),
        "setLogin" => {
            let start = find_app().filter(|a| a.folder.is_none()).map(|a| a.exe).or_else(|| env::current_exe().ok()).unwrap_or_default();
            let cmd = format!("\"{}\"", start.display());
            sys::set_login((a.first() == Some(&true.into())).then_some(&cmd)).map(|_| Value::Null).map_err(plain)?
        }
        "canProtect" => vault().is_some().into(),
        "protect" => b64(&vault().and_then(|v| v.lock(s(0))).ok_or_else(|| plain("could not be encrypted".into()))?).into(),
        "unprotect" => vault().and_then(|v| v.unlock(&unb64(s(0)))).ok_or_else(|| plain("could not be decrypted".into()))?.into(),
        _ => return Err(plain(format!("{name} is not known here"))),
    })
}

// ---- answered later ----

fn begin(name: &str, a: Vec<Value>, body: Vec<u8>, id: u32, tx: Sender<News>) -> Running {
    let say = move |kind, data| { let _ = tx.send((id, kind, data)); };
    let first = a.first().cloned().unwrap_or_default();
    let s = |i: usize| a.get(i).and_then(Value::as_str).unwrap_or("").to_string();
    let none = || Box::new(|_: &Value, _: Vec<u8>| {}) as Running;
    match name {
        "http" => {
            let headers = a[2].as_array().into_iter().flatten().map(|h| (h[0].as_str().unwrap_or("").into(), h[1].as_str().map_or_else(|| h[1].to_string(), String::from))).collect();
            let stop = http::start(s(0), s(1), headers, body, move |n| match n {
                http::News::Head(status, h) => say("head", Data::Text(json!({ "status": status, "headers": h.into_iter().collect::<HashMap<_, _>>() }).to_string())),
                http::News::Data(d) => say("data", Data::Bytes(d)),
                http::News::End => say("end", Data::None),
                http::News::Fail(e) => say("fail", Data::Text(e)),
            });
            Box::new(move |_, _| stop())
        }
        "spawn" => program(a, say),
        "helper" => helper(say),
        "pipe" => {
            let name = s(0);
            spawn(move || {
                let Ok(mut f) = fs::File::open(name) else { return say("fail", Data::Text("could not connect".into())) };
                let mut buf = vec![0u8; 1 << 16];
                while let Ok(n @ 1..) = f.read(&mut buf) { say("data", Data::Bytes(buf[..n].to_vec())); }
                say("end", Data::None);
            });
            none()
        }
        "ask" => { spawn(move || say("done", Data::Text(sys::ask(&first).to_string()))); none() }
        "choose" => { spawn(move || say("done", Data::Text(sys::choose(&first).to_string()))); none() }
        "open" => { spawn(move || match sys::open(first.as_str().unwrap_or("")) { Ok(()) => say("done", Data::None), Err(e) => say("fail", Data::Text(e)) }); none() }
        "hotkey" => {
            let key = s(0).chars().last().unwrap_or(' ') as u32; // always Ctrl+Shift and a letter
            let (give, got) = channel();
            spawn(move || unsafe {
                let _ = give.send(GetCurrentThreadId());
                if RegisterHotKey(null_mut(), 1, MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT, key) == 0 { return; }
                let mut m: MSG = zeroed();
                while GetMessageW(&mut m, null_mut(), 0, 0) > 0 { if m.message == WM_HOTKEY { say("pressed", Data::None); } }
                UnregisterHotKey(null_mut(), 1);
            });
            let thread = got.recv().unwrap_or(0);
            Box::new(move |_, _| unsafe { PostThreadMessageW(thread, WM_QUIT, 0 as WPARAM, 0); })
        }
        _ => { say("fail", Data::Text(format!("{name} is not known here"))); none() }
    }
}

/// Another program, with what it writes sent over as it comes.
fn program(a: Vec<Value>, say: impl Fn(&'static str, Data) + Clone + Send + 'static) -> Running {
    let (file, o) = (a[0].as_str().unwrap_or("").to_string(), &a[2]);
    let args: Vec<&str> = a[1].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let mut c = if o["shell"] == true {
        let mut c = Command::new("cmd.exe");
        c.raw_arg(format!("/d /s /c \"{}\"", std::iter::once(file.as_str()).chain(args).collect::<Vec<_>>().join(" ")));
        c
    } else { let mut c = Command::new(&file); c.args(args); c };
    c.envs(o["env"].as_object().into_iter().flatten().filter_map(|(k, v)| Some((k, v.as_str()?))));
    if let Some(d) = o["cwd"].as_str() { c.current_dir(d); }
    if o["show"] != true { c.creation_flags(CREATE_NO_WINDOW); }
    let quiet = o["quiet"] == true;
    let pipe = || if quiet { Stdio::null() } else { Stdio::piped() };
    let mut child = match c.stdin(pipe()).stdout(pipe()).stderr(pipe()).spawn() {
        Ok(c) => c,
        Err(e) => { say("fail", Data::Text(file_error(e).0)); return Box::new(|_, _| {}); }
    };
    say("pid", Data::Text(child.id().to_string()));
    let (over, drained) = channel::<()>();
    let read = |from: Option<Box<dyn Read + Send>>, kind: &'static str| {
        let (say, over) = (say.clone(), over.clone());
        if let Some(mut f) = from { spawn(move || { let mut b = vec![0u8; 1 << 16]; while let Ok(n @ 1..) = f.read(&mut b) { say(kind, Data::Bytes(b[..n].to_vec())); } drop(over); }); }
    };
    read(child.stdout.take().map(|o| Box::new(o) as _), "out");
    read(child.stderr.take().map(|o| Box::new(o) as _), "err");
    drop(over);
    let (write, to_write) = channel::<Vec<u8>>();
    if let Some(mut f) = child.stdin.take() { spawn(move || for b in to_write { if f.write_all(&b).and_then(|_| f.flush()).is_err() { return; } }); }
    let handle = child.as_handle().try_clone_to_owned().ok();
    spawn(move || {
        let code = child.wait().ok().and_then(|s| s.code());
        // the last of what it wrote comes first, unless something it started holds on to the line
        let _ = drained.recv_timeout(Duration::from_millis(500));
        say("exit", Data::Text(code.unwrap_or(1).to_string()));
    });
    let write = RefCell::new(Some(write));
    Box::new(move |what, body| match what.as_str() {
        Some("write") => if let Some(w) = &*write.borrow() { let _ = w.send(body); },
        Some("end") => { write.borrow_mut().take(); }
        Some("stop") => if let Some(h) = &handle { unsafe { TerminateProcess(h.as_raw_handle() as _, 1); } },
        _ => {}
    })
}

/// The real Electron, for what needs a web browser (helper.js). It leaves when its line closes.
fn helper(say: impl Fn(&'static str, Data) + Clone + Send + 'static) -> Running {
    let failed = |e: &str| { say("fail", Data::Text(e.into())); Box::new(|_: &Value, _: Vec<u8>| {}) as Running };
    let (Some(app), Some(line)) = (find_app(), Line::open()) else { return failed("the Bloop app was not found") };
    let mut c = app.start();
    c.args(["--companion=helper".to_string(), format!("--pipe={}", line.name)]);
    if let Some(d) = arg("user-data-dir") { c.arg(format!("--user-data-dir={d}")); }
    let Ok(mut child) = c.stdout(Stdio::piped()).spawn() else { return failed("the Bloop app did not start") };
    unsafe { AllowSetForegroundWindow(child.id()); }
    let out = child.stdout.take();
    spawn(move || {
        if let Some(o) = out { for l in BufReader::new(o).lines().map_while(Result::ok) { if let Some(l) = l.strip_prefix("bloop:") { say("line", Data::Text(l.into())); } } }
        let _ = child.wait();
        say("end", Data::None);
    });
    let line = RefCell::new(Some(line));
    Box::new(move |m, _| if m == "stop" { line.borrow_mut().take(); } else if let Some(l) = &*line.borrow() { l.send(&m.to_string(), &[]); })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs a script with what main.js gets; it fails by throwing.
    fn js(code: &str) {
        let code = format!("const same = (a, b) => {{ const x = JSON.stringify(a), y = JSON.stringify(b); if (x !== y) throw new Error(x + ' is not ' + y); }};
            (async () => {{ {code} }})().then(() => process.stdout.write(''), (e) => {{ __log(e.message + '\\n' + e.stack); __quit(7); }});");
        let end = std::thread::Builder::new().stack_size(16 << 20).spawn(move || live(Some(&code))).unwrap().join().unwrap();
        assert_eq!(end, 0);
    }

    #[test]
    fn paths_and_files_work_like_in_node() {
        js(r#"
            const path = require('path'), fs = require('fs'), os = require('os');
            same(path.join('C:\\a', '..', 'b', './c.txt'), 'C:\\b\\c.txt');
            same([path.basename('C:\\x\\Foo.lnk', '.lnk'), path.extname('a.b.EXE'), path.extname('.env'), path.dirname('C:\\a\\b')], ['Foo', '.EXE', '', 'C:\\a']);
            same([path.resolve('C:\\v', 'a/../../../x'), path.resolve('C:\\v', '\\w'), path.resolve('C:\\v', 'D:\\z')], ['C:\\x', 'C:\\w', 'D:\\z']);
            same([path.relative('C:\\v', 'C:\\v\\n\\a.md'), path.relative('C:\\v\\x', 'C:\\V\\y'), path.relative('C:\\v', 'D:\\z')], ['n\\a.md', '..\\y', 'D:\\z']);
            same([path.isAbsolute('C:\\a'), path.isAbsolute('\\\\pc\\share'), path.isAbsolute('a\\b')], [true, true, false]);
            const d = path.join(os.tmpdir(), 'bloop-js-' + process.pid), f = path.join(d, 'é.json');
            fs.mkdirSync(d, { recursive: true });
            fs.writeFileSync(f, 'é😀\ud83d', 'utf8');
            same(fs.readFileSync(f, 'utf8'), 'é😀\ufffd');
            fs.appendFileSync(f, '!');
            same([fs.statSync(f).size, fs.statSync(f).isFile(), fs.lstatSync(d).isDirectory(), fs.readdirSync(d)], [10, true, true, ['é.json']]);
            for (const [what, code] of [[() => fs.writeFileSync(f, 'x', { flag: 'wx' }), 'EEXIST'], [() => fs.readFileSync(d + '\\no', 'utf8'), 'ENOENT'], [() => fs.unlinkSync(d + '\\no'), 'ENOENT']]) {
                let got; try { what(); } catch (e) { got = e.code; } same(got, code);
            }
            fs.renameSync(f, d + '\\b'); same(fs.existsSync(f), false);
            fs.rmSync(d, { recursive: true, force: true }); same(fs.existsSync(d), false);
        "#);
    }

    #[test]
    fn dates_follow_the_clock_change_of_the_day() {
        js(r#"
            const d = new Date(2026, 6, 4, 9, 30), w = new Date(2026, 11, 31, 23, 5);
            same([d.getFullYear(), d.getMonth(), d.getDate(), d.getDay(), d.getHours(), d.getMinutes()], [2026, 6, 4, 6, 9, 30]);
            same([w.getHours(), w.getDate(), w.toDateString()], [23, 31, 'Thu Dec 31 2026']);
            same(d.getTimezoneOffset(), -__call_offset(d)); same(w.getTimezoneOffset(), -__call_offset(w));
            const s = new Date(2026, 2, 1, 9); for (let i = 0; i < 60; i++) { s.setDate(s.getDate() + 1); same(s.getHours(), 9); } // past the change in spring
            same([s.getMonth(), s.getDate()], [3, 30]);
            s.setHours(25, 0, 0, 0); same([s.getDate(), s.getHours()], [1, 1]);
            same(Date.parse('2026-12-31T10:00:00Z'), Date.UTC(2026, 11, 31, 10));
            same([new Date('2026-07-04T09:30:00').getTime(), new Date('2026-07-04').getTime()], [d.getTime(), Date.UTC(2026, 6, 4)]);
            if (!/^Sat Jul 04 2026 09:30:00 GMT[+-]\d{4}$/.test(d.toString())) throw new Error(d.toString());
            if (!/^Thursday, December 31, 2026 at .*05/.test(w.toLocaleString([], { dateStyle: 'full', timeStyle: 'short' }))) throw new Error(w.toLocaleString([], { dateStyle: 'full' }));
            same(w.toLocaleDateString([], { weekday: 'short' }), 'Thu');
            same(JSON.stringify(new Date(0)), '"1970-01-01T00:00:00.000Z"');
        "#.replace("__call_offset(", "((x) => JSON.parse(__call('offset', JSON.stringify([x.getTime()]))).ok)(").as_str());
    }

    #[test]
    fn text_addresses_and_waiting() {
        js(r#"
            const all = Buffer.from('aé€😀z'), dec = new TextDecoder(); let out = '';
            for (let i = 0; i < all.length; i++) out += dec.decode(all.subarray(i, i + 1), { stream: true });
            same(out, 'aé€😀z');
            same([Buffer.from('é').toString('base64'), Buffer.from('w6k=', 'base64').toString('utf8'), Buffer.from('hi', 'utf16le').toString('base64')], ['w6k=', 'é', 'aABpAA==']);
            const u = new URL('HTTP://Exa mple.com'.replace(' ', '') + ':80/a b?x=1&y=%20z#h');
            same([u.href, u.protocol, u.searchParams.get('y'), u.searchParams.get('n')], ['http://example.com/a%20b?x=1&y=%20z#h', 'http:', ' z', null]);
            let bad = 0; for (const t of ['nope', 'http://', 'http://a b/']) try { new URL(t); } catch { bad++; } same(bad, 3);
            same(new URL('javascript:alert(1)').protocol, 'javascript:');
            const order = []; setTimeout(() => order.push(3), 30); setTimeout(() => order.push(2), 5); const no = setTimeout(() => order.push('no'), 10); clearTimeout(no); Promise.resolve().then(() => order.push(1));
            await new Promise((r) => setTimeout(r, 60)); same(order, [1, 2, 3]);
            const a = structuredClone({ d: new Date(5), m: new Map([[1, { x: [undefined, 2] }]]), f: new Float32Array([1, 2]) }); same([a.d.getTime(), a.m.get(1).x[1], a.f[1]], [5, 2, 2]);
            const c = new AbortController(); let why; c.signal.addEventListener('abort', () => { why = c.signal.reason; }); c.abort('stalled'); same(why, 'stalled');
            try { await fetch('http://127.0.0.1:9/'); } catch (e) { same([e.message, e.cause.code], ['fetch failed', 'ECONNREFUSED']); }
        "#);
    }

    #[test]
    fn runs_other_programs() {
        js(r#"
            const { spawn, execFile, exec } = require('child_process');
            const p = spawn('cmd.exe', ['/d', '/q', '/c', 'set /p x= & call echo got %x% & exit 3']); let out = '';
            p.stdout.on('data', (d) => { out += d; }); p.stdin.write('héllo\r\n');
            same(await new Promise((r) => p.on('exit', r)), 3); if (!out.includes('got h')) throw new Error(out);
            same(await new Promise((r) => execFile('cmd.exe', ['/c', 'echo %B_X%'], { env: { ...process.env, B_X: 'a b' } }, (e, o) => r([!!e, o.trim()]))), [false, 'a b']);
            same(await new Promise((r) => exec('echo one&& echo "t w o"', {}, (e, o) => r(o.replace(/\s+/g, ' ').trim()))), 'one "t w o"');
            same((await new Promise((r) => spawn('no-such-program-here.exe').on('error', r))).code, 'ENOENT');
            const t = __now(); const late = await new Promise((r) => execFile('ping.exe', ['-n', '20', '127.0.0.1'], { timeout: 300 }, (e) => r(e.killed))); same([late, __now() - t < 5000], [true, true]);
        "#);
    }

    #[test]
    fn has_every_script_main_js_asks_for() {
        for (name, text) in FILES.iter().filter(|f| f.0.ends_with(".js")) {
            for file in text.split("require('./").skip(1).filter_map(|t| t.split('\'').next()) {
                let file = if file.contains('.') { file.to_string() } else { format!("{file}.js") };
                assert!(FILES.iter().any(|f| f.0 == file) || ["rust/bake/main.js", "helper.js"].contains(&file.as_str()), "{name} wants {file}");
            }
        }
    }
}
