//! Web requests for the chat's code (fetch in js/host.js), through WinHTTP, which is part of Windows. An answer arrives piece
//! by piece, and a request can be stopped at any time.
use crate::wide;
use std::{ffi::c_void, ptr::{null, null_mut}, sync::{mpsc::{channel, Sender}, OnceLock}};
use windows_sys::Win32::{Foundation::GetLastError, Networking::WinHttp::*};

pub enum News { /** status, and name and value of each header */ Head(u32, Vec<(String, String)>), Data(Vec<u8>), End, Fail(String) }
enum Step { Done(u32, usize), Failed(u32), Closed, Stop }

/// What WinHTTP tells us goes to the thread of that request, which alone touches its handle.
unsafe extern "system" fn told(_h: *mut c_void, to: usize, what: u32, info: *mut c_void, len: u32) {
    if to == 0 { return; }
    let step = match what {
        WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE | WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE => Step::Done(what, 0),
        WINHTTP_CALLBACK_STATUS_DATA_AVAILABLE => Step::Done(what, *(info as *const u32) as usize),
        WINHTTP_CALLBACK_STATUS_READ_COMPLETE => Step::Done(what, len as usize),
        WINHTTP_CALLBACK_STATUS_REQUEST_ERROR => Step::Failed((*(info as *const WINHTTP_ASYNC_RESULT)).dwError),
        // the last we hear about this request. Freed here: the other side goes on as soon as it hears it, while this may still be sending
        WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING => { let _ = Box::from_raw(to as *mut Sender<Step>).send(Step::Closed); return; }
        _ => return,
    };
    let _ = (*(to as *const Sender<Step>)).send(step);
}

/// One for this PC's own servers (Ollama, LM Studio), which no proxy may see, and one for the rest.
fn session(local: bool) -> *mut c_void {
    static ALL: [OnceLock<usize>; 2] = [OnceLock::new(), OnceLock::new()];
    *ALL[local as usize].get_or_init(|| unsafe {
        let s = WinHttpOpen(wide("Bloop").as_ptr(), if local { WINHTTP_ACCESS_TYPE_NO_PROXY } else { WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY }, null(), null(), WINHTTP_FLAG_ASYNC);
        WinHttpSetStatusCallback(s, Some(told), WINHTTP_CALLBACK_FLAG_ALL_NOTIFICATIONS, 0);
        // no limit on waiting for an answer: a model can think for minutes, and agent.js has its own limits
        WinHttpSetTimeouts(s, 15_000, 15_000, 120_000, 0);
        s as usize
    }) as *mut c_void
}

fn name(e: u32) -> String {
    let n = match e {
        ERROR_WINHTTP_NAME_NOT_RESOLVED => "ENOTFOUND", ERROR_WINHTTP_CANNOT_CONNECT => "ECONNREFUSED", ERROR_WINHTTP_TIMEOUT => "ETIMEDOUT",
        ERROR_WINHTTP_CONNECTION_ERROR => "ECONNRESET", ERROR_WINHTTP_SECURE_FAILURE => "the secure connection failed", _ => return format!("error {e}"),
    };
    n.into()
}

/// Starts a request. `stop` ends it, after which nothing more is told.
pub fn start(method: String, url: String, headers: Vec<(String, String)>, body: Vec<u8>, tell: impl Fn(News) + Send + 'static) -> impl Fn() + Send {
    let (tx, rx) = channel();
    let stop = tx.clone();
    std::thread::spawn(move || {
        let Ok(at) = url::Url::parse(&url) else { return tell(News::Fail("the address is not valid".into())) };
        let (Some(host), secure) = (at.host_str(), at.scheme() == "https") else { return tell(News::Fail("the address is not valid".into())) };
        if !secure && at.scheme() != "http" { return tell(News::Fail("the address is not a web address".into())); }
        let bad = |s: &str| s.chars().any(|c| c.is_control());
        if headers.iter().any(|(k, v)| bad(k) || bad(v)) { return tell(News::Fail("a header is not valid".into())); }
        let local = matches!(host, "127.0.0.1" | "localhost" | "[::1]");
        let path = &at[url::Position::BeforePath..url::Position::AfterQuery];
        unsafe {
            let server = WinHttpConnect(session(local), wide(host.trim_matches(['[', ']'])).as_ptr(), at.port_or_known_default().unwrap_or(0), 0);
            let req = if server.is_null() { null_mut() } else { WinHttpOpenRequest(server, wide(&method).as_ptr(), wide(path).as_ptr(), null(), null(), null(), if secure { WINHTTP_FLAG_SECURE } else { 0 }) };
            if req.is_null() { let e = GetLastError(); WinHttpCloseHandle(server); return tell(News::Fail(name(e))); }
            let to = Box::into_raw(Box::new(tx));
            let set = |what: u32, v: u32| { WinHttpSetOption(req, what, (&v as *const u32).cast(), 4); };
            WinHttpSetOption(req, WINHTTP_OPTION_CONTEXT_VALUE, (&(to as usize) as *const usize).cast(), size_of::<usize>() as u32);
            set(WINHTTP_OPTION_DECOMPRESSION, 3); // gzip and deflate
            set(WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_DISABLE_COOKIES);
            // a request that carries a key is never sent on to another address
            if headers.iter().any(|(k, _)| ["authorization", "x-api-key"].contains(&k.to_lowercase().as_str())) { set(WINHTTP_OPTION_REDIRECT_POLICY, 0); }
            let lines = wide(&headers.iter().map(|(k, v)| format!("{k}: {v}\r\n")).collect::<String>());
            let mut buf: Vec<u8> = vec![];
            let mut closed = false;
            // waits for one step; None when it is over
            let mut wait = || match rx.recv() {
                Ok(Step::Done(what, n)) => Ok((what, n)),
                Ok(Step::Failed(e)) => Err(Some(e)),
                Ok(Step::Closed) => { closed = true; Err(None) }
                Ok(Step::Stop) | Err(_) => Err(None),
            };
            let ok = |r: i32| if r == 0 { Err(Some(GetLastError())) } else { Ok(()) };
            let mut go = || -> Result<(), Option<u32>> {
                ok(WinHttpSendRequest(req, lines.as_ptr(), u32::MAX, if body.is_empty() { null() } else { body.as_ptr().cast() }, body.len() as u32, body.len() as u32, to as usize))?;
                wait()?;
                ok(WinHttpReceiveResponse(req, null_mut()))?;
                wait()?;
                let (mut status, mut n) = (0u32, 4u32);
                ok(WinHttpQueryHeaders(req, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, null(), (&mut status as *mut u32).cast(), &mut n, null_mut()))?;
                let mut n = 0;
                WinHttpQueryHeaders(req, WINHTTP_QUERY_RAW_HEADERS_CRLF, null(), null_mut(), &mut n, null_mut());
                let mut raw = vec![0u16; n as usize / 2 + 1];
                WinHttpQueryHeaders(req, WINHTTP_QUERY_RAW_HEADERS_CRLF, null(), raw.as_mut_ptr().cast(), &mut n, null_mut());
                let raw = String::from_utf16_lossy(&raw[..n as usize / 2]);
                tell(News::Head(status, raw.lines().filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().into(), v.trim().into())).collect()));
                loop {
                    ok(WinHttpQueryDataAvailable(req, null_mut()))?;
                    let (_, n) = wait()?;
                    if n == 0 { return Ok(()); }
                    buf.resize(n.min(1 << 16), 0);
                    ok(WinHttpReadData(req, buf.as_mut_ptr().cast(), buf.len() as u32, null_mut()))?;
                    let (_, n) = wait()?;
                    if n == 0 { return Ok(()); }
                    tell(News::Data(buf[..n].to_vec()));
                }
            };
            let end = go();
            // `buf` and `body` must outlive the handle: WinHTTP says when it has let go of them
            WinHttpCloseHandle(req);
            while !closed { if let Ok(Step::Closed) | Err(_) = rx.recv() { closed = true; } }
            WinHttpCloseHandle(server);
            match end { Ok(()) => tell(News::End), Err(Some(e)) => tell(News::Fail(name(e))), Err(None) => {} }
        }
    });
    move || { let _ = stop.send(Step::Stop); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::{Read, Write}, net::TcpListener, time::Duration};

    /// A tiny server: answers one request with `reply`, in pieces.
    fn serve(pieces: Vec<&'static str>, then: impl FnOnce(String, std::net::TcpStream) + Send + 'static) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}/a%20b?q=1", l.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut got = vec![0; 4000];
            let mut n = s.read(&mut got).unwrap();
            while !String::from_utf8_lossy(&got[..n]).ends_with("body!") && n < 4000 { n += s.read(&mut got[n..]).unwrap(); }
            for p in pieces { s.write_all(p.as_bytes()).unwrap(); s.flush().unwrap(); std::thread::sleep(Duration::from_millis(30)); }
            then(String::from_utf8_lossy(&got[..n]).into(), s);
        });
        at
    }

    #[test]
    fn sends_and_reads_piece_by_piece() {
        let (ask, asked) = channel();
        let at = serve(vec!["HTTP/1.1 201 Fine\r\nX-One: 1\r\nConnection: close\r\n\r\n", "first", "second"], move |q, _| { let _ = ask.send(q); });
        let (tx, rx) = channel();
        let _stop = start("POST".into(), at, vec![("X-Test".into(), "yes".into())], b"body!".to_vec(), move |n| { let _ = tx.send(n); });
        let mut text = String::new();
        let mut pieces = 0;
        loop {
            match rx.recv_timeout(Duration::from_secs(5)).unwrap() {
                News::Head(s, h) => { assert_eq!(s, 201); assert!(h.contains(&("X-One".into(), "1".into()))); }
                News::Data(d) => { pieces += 1; text += &String::from_utf8_lossy(&d); }
                News::End => break,
                News::Fail(e) => panic!("{e}"),
            }
        }
        assert!(text == "firstsecond" && pieces == 2, "{text} in {pieces}");
        let q = asked.recv().unwrap();
        assert!(q.starts_with("POST /a%20b?q=1 ") && q.contains("X-Test: yes") && q.ends_with("body!"), "{q}");
    }

    #[test]
    fn a_stopped_request_hangs_up_and_says_nothing_more() {
        let (gone, hung_up) = channel();
        let at = serve(vec!["HTTP/1.1 200 OK\r\n\r\n", "x"], move |_, mut s| { let _ = gone.send(!matches!(s.read(&mut [0; 9]), Ok(1..))); });
        let (tx, rx) = channel();
        let stop = start("POST".into(), at, vec![], b"body!".to_vec(), move |n| { let _ = tx.send(n); });
        while !matches!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), News::Data(_)) {}
        stop();
        assert!(hung_up.recv_timeout(Duration::from_secs(5)).unwrap());
        assert!(rx.recv_timeout(Duration::from_secs(5)).is_err());
    }

    #[test]
    fn says_why_it_failed() {
        let (tx, rx) = channel();
        let _stop = start("GET".into(), "http://127.0.0.1:9/".into(), vec![], vec![], move |n| { let _ = tx.send(n); });
        assert!(matches!(rx.recv_timeout(Duration::from_secs(10)).unwrap(), News::Fail(e) if e == "ECONNREFUSED"));
    }
}
