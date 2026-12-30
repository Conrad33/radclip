//! Downloads with Windows' own HTTP client, WinHTTP: several at once over connections that stay open, in one
//! session for as long as a `Web` lives. It takes care of HTTP/2, packed replies and the user's proxy.

use super::cache::{MAX_GROUP, Traffic};
use std::cell::UnsafeCell;
use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Sender};
use std::time::{Duration, Instant};
use windows::Win32::Networking::WinHttp::*;
use windows::core::{HSTRING, w};

/// How long each step of a download can take, and all of one, in milliseconds.
const CONNECT: i32 = 10_000;
const REPLY: i32 = 30_000;
const WHOLE: Duration = Duration::from_secs(60);
/// How often a download is tried again, and the longest wait a busy site can ask for before that.
const AGAIN: u32 = 2;
const LONGEST: Duration = Duration::from_secs(20);
/// How soon downloads stop when they're no longer needed.
const LOOK: Duration = Duration::from_millis(20);
/// How much of a reply is read at a time.
const PART: usize = 16 << 10;

/// A session, connection or request.
struct Handle(*mut c_void);

// SAFETY: WinHTTP's handles can be used and closed from any thread.
unsafe impl Send for Handle {}

impl Handle {
    fn new(h: *mut c_void) -> Option<Self> {
        (!h.is_null()).then_some(Self(h))
    }

    fn set(&self, option: u32, value: &[u8]) -> bool {
        // SAFETY: the handle is open, and WinHTTP copies the value.
        unsafe { WinHttpSetOption(Some(self.0), option, Some(value)) }.is_ok()
    }

    /// A number from a reply's headers. Not asked for as one, as WinHTTP only gives some that way.
    fn number(&self, header: u32) -> Option<u32> {
        let mut text = [0u16; 16];
        let mut size = size_of_val(&text) as u32;
        // SAFETY: the text is as large as `size` says, and both outlive the call.
        unsafe { WinHttpQueryHeaders(self.0, header, None, Some(text.as_mut_ptr().cast()), &raw mut size, null_mut()) }.ok()?;
        String::from_utf16_lossy(text.get(..size as usize / 2)?).trim().parse().ok()
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: it's open, and nothing uses it after this.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// What WinHTTP's threads say about a download.
enum News {
    Sent,
    Replied,
    /// nothing at its end
    Part(Vec<u8>),
    Failed(u32),
}

/// What a request's callbacks need. WinHTTP has it from when the request is made until it says that's closed.
struct Context {
    number: usize,
    tell: Sender<(usize, News)>,
    /// only WinHTTP writes here
    part: UnsafeCell<[u8; PART]>,
}

/// Called by WinHTTP, on its threads.
///
/// # Safety
/// `context` is 0 or a `Context` from `Box::into_raw`, and `info` is what WinHTTP says it is for `status`.
unsafe extern "system" fn told(_: *mut c_void, context: usize, status: u32, info: *mut c_void, length: u32) {
    let context = context as *mut Context;
    if context.is_null() {
        return;
    }
    if status == WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING {
        // SAFETY: this is the last call for the request, so nothing uses its context or writes to its part any more.
        drop(unsafe { Box::from_raw(context) });
        return;
    }
    // SAFETY: the context lives until the call above.
    let (number, tell) = unsafe { ((*context).number, &(*context).tell) };
    let news = match status {
        WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE => News::Sent,
        WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE => News::Replied,
        WINHTTP_CALLBACK_STATUS_READ_COMPLETE if length == 0 => News::Part(vec![]),
        // SAFETY: `info` is the part that was read into, `length` of which is written. No other read is going on.
        WINHTTP_CALLBACK_STATUS_READ_COMPLETE => {
            News::Part(unsafe { std::slice::from_raw_parts(info.cast::<u8>(), length as usize) }.to_vec())
        }
        // SAFETY: `info` is this result for this status.
        WINHTTP_CALLBACK_STATUS_REQUEST_ERROR => News::Failed(unsafe { (*info.cast::<WINHTTP_ASYNC_RESULT>()).dwError }),
        _ => return,
    };
    let _ = tell.send((number, news));
}

/// A download that's going on. Closing its request stops it.
struct Going {
    request: Handle,
    context: *mut Context,
    /// which one of those asked for, and how often it was tried before
    which: usize,
    tries: u32,
    until: Instant,
    file: Option<File>,
    size: usize,
}

impl Going {
    fn read(&self) -> bool {
        // SAFETY: the context lives until the request is closed, which it isn't, and only one read is asked
        // for at a time. Its size isn't asked for, as that comes with the callback.
        unsafe { WinHttpReadData(self.request.0, (*self.context).part.get().cast(), PART as u32, null_mut()) }.is_ok()
    }
}

/// How a download ended.
enum End {
    Whole,
    /// it's worth trying again, after what the site says if it did
    Busy(Option<Duration>),
    Failed,
}

/// A site.
pub struct Web {
    // closed in this order
    to: Handle,
    _session: Handle,
    secure: bool,
    /// how many downloads go on at once
    many: usize,
}

impl Web {
    /// Nothing is sent yet. Everything is over HTTPS if `secure`; only tests aren't.
    pub fn new(site: &str, port: u16, secure: bool, many: usize) -> Option<Self> {
        let proxy = if secure { WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY } else { WINHTTP_ACCESS_TYPE_NO_PROXY };
        // SAFETY: the texts outlive the call.
        let session = Handle::new(unsafe { WinHttpOpen(w!("RadPlayer"), proxy, None, None, WINHTTP_FLAG_ASYNC) })?;
        // never from HTTPS to anything less
        if !session.set(WINHTTP_OPTION_REDIRECT_POLICY, &WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP.to_ne_bytes()) {
            return None;
        }
        // without these, on an old Windows, it's only slower
        session.set(WINHTTP_OPTION_ENABLE_HTTP_PROTOCOL, &WINHTTP_PROTOCOL_FLAG_HTTP2.to_ne_bytes());
        session.set(WINHTTP_OPTION_DECOMPRESSION, &(WINHTTP_DECOMPRESSION_FLAG_GZIP | WINHTTP_DECOMPRESSION_FLAG_DEFLATE).to_ne_bytes());
        let which = WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE
            | WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE
            | WINHTTP_CALLBACK_STATUS_READ_COMPLETE
            | WINHTTP_CALLBACK_STATUS_REQUEST_ERROR
            | WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING;
        // SAFETY: the session is open, and requests made from it have a `Context` or 0 as theirs.
        let to = unsafe {
            WinHttpSetTimeouts(session.0, CONNECT, CONNECT, REPLY, REPLY).ok()?;
            WinHttpSetStatusCallback(session.0, Some(told), which, 0);
            WinHttpConnect(session.0, &HSTRING::from(site), port, 0)
        };
        Some(Self { to: Handle::new(to)?, _session: session, secure, many })
    }

    /// Asks for one, which is number `number`.
    fn ask(&self, path: &str, number: usize, (which, tries): (usize, u32), tell: &Sender<(usize, News)>) -> Option<Going> {
        let flags = if self.secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
        // SAFETY: the connection is open, and the texts outlive the call.
        let request = Handle::new(unsafe { WinHttpOpenRequest(self.to.0, None, &HSTRING::from(path), None, None, null(), flags) })?;
        // nothing about the user is kept or sent
        if !request.set(WINHTTP_OPTION_DISABLE_FEATURE, &(WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION).to_ne_bytes()) {
            return None;
        }
        let context = Box::into_raw(Box::new(Context { number, tell: tell.clone(), part: UnsafeCell::new([0; PART]) }));
        if !request.set(WINHTTP_OPTION_CONTEXT_VALUE, &(context as usize).to_ne_bytes()) {
            // SAFETY: WinHTTP didn't take it, so it's still only here.
            drop(unsafe { Box::from_raw(context) });
            return None;
        }
        let going = Going { request, context, which, tries, until: Instant::now() + WHOLE, file: None, size: 0 };
        // SAFETY: the request is open, sends nothing else, and has the context that it's given again.
        unsafe { WinHttpSendRequest(going.request.0, None, None, 0, 0, context as usize) }.ok()?;
        Some(going)
    }

    /// Downloads each path of the site to a file, and counts them as they end. One that failed leaves no file.
    /// It stops once `traffic` is closed.
    pub fn get(&self, all: &[(String, PathBuf)], traffic: &Traffic) {
        let (tell, told) = mpsc::channel();
        let mut left: VecDeque<(usize, u32)> = (0..all.len()).map(|i| (i, 0)).collect();
        let mut going: HashMap<usize, Going> = HashMap::new();
        let mut number = 0;
        // a busy site isn't asked for anything until then
        let mut from = Instant::now();
        while !(traffic.closed.load(Ordering::Relaxed) || left.is_empty() && going.is_empty()) {
            while going.len() < self.many && Instant::now() >= from {
                let Some(next) = left.pop_front() else { break };
                number += 1;
                match self.ask(&all[next.0].0, number, next, &tell) {
                    Some(g) => _ = going.insert(number, g),
                    None => _ = traffic.done.fetch_add(1, Ordering::Relaxed),
                }
            }
            let mut ended = vec![];
            if let Ok((n, news)) = told.recv_timeout(LOOK)
                && let Some(g) = going.get_mut(&n)
            {
                ended.extend(g.go_on(news, &all[g.which].1).map(|e| (n, e)));
            }
            let now = Instant::now();
            ended.extend(going.iter().filter(|(_, g)| now > g.until).map(|(n, _)| (*n, End::Failed)));
            for (n, end) in ended {
                let Some(Going { which, tries, file, .. }) = going.remove(&n) else { continue };
                drop(file);
                if !matches!(end, End::Whole) {
                    let _ = std::fs::remove_file(&all[which].1);
                }
                let wait = match end {
                    End::Busy(wait) if tries < AGAIN => Some(wait.unwrap_or(Duration::from_secs(1 << tries))),
                    _ => None,
                };
                if let Some(wait) = wait.filter(|w| *w <= LONGEST) {
                    left.push_back((which, tries + 1));
                    from = from.max(now + wait);
                } else {
                    traffic.done.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        for g in going.into_values() {
            let to = &all[g.which].1;
            drop(g);
            let _ = std::fs::remove_file(to);
        }
    }
}

impl Going {
    /// The next step after what WinHTTP says, or how it ended.
    fn go_on(&mut self, news: News, to: &PathBuf) -> Option<End> {
        let next = match news {
            // SAFETY: the request is open and was sent.
            News::Sent => unsafe { WinHttpReceiveResponse(self.request.0, null_mut()) }.is_ok(),
            News::Replied => match self.request.number(WINHTTP_QUERY_STATUS_CODE) {
                Some(200) => {
                    self.file = File::create(to).ok();
                    self.file.is_some() && self.read()
                }
                Some(408 | 429 | 500 | 502 | 503 | 504) => {
                    let wait = self.request.number(WINHTTP_QUERY_RETRY_AFTER);
                    return Some(End::Busy(wait.map(|s| Duration::from_secs(s.into()))));
                }
                _ => false,
            },
            News::Part(p) if p.is_empty() => return Some(End::Whole),
            News::Part(p) => {
                self.size += p.len();
                let kept = self.size <= MAX_GROUP && self.file.as_mut().is_some_and(|f| f.write_all(&p).is_ok());
                kept && self.read()
            }
            News::Failed(ERROR_WINHTTP_TIMEOUT | ERROR_WINHTTP_CONNECTION_ERROR | ERROR_WINHTTP_RESEND_REQUEST) => {
                return Some(End::Busy(None));
            }
            News::Failed(_) => false,
        };
        (!next).then_some(End::Failed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::sync::atomic::AtomicUsize;
    use std::sync::{Arc, Mutex};

    /// What a server was asked for: each request's lines, and how many connections there were.
    #[derive(Default)]
    struct Asked {
        requests: Mutex<Vec<Vec<String>>>,
        connections: AtomicUsize,
    }

    /// A server on this computer. `reply` gives what's sent for a path, and nothing for no reply at all.
    fn server(reply: impl Fn(&str) -> Vec<u8> + Send + Sync + 'static) -> (u16, Arc<Asked>) {
        let on = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = on.local_addr().unwrap().port();
        let (asked, reply) = (Arc::new(Asked::default()), Arc::new(reply));
        let log = asked.clone();
        std::thread::spawn(move || {
            for mut to in on.incoming().map_while(Result::ok) {
                log.connections.fetch_add(1, Ordering::Relaxed);
                let (log, reply) = (log.clone(), reply.clone());
                std::thread::spawn(move || {
                    let mut lines = BufReader::new(to.try_clone().unwrap()).lines().map_while(Result::ok);
                    loop {
                        let head: Vec<String> = lines.by_ref().take_while(|l| !l.is_empty()).collect();
                        let Some(path) = head.first().and_then(|l| l.split(' ').nth(1)).map(String::from) else { return };
                        log.requests.lock().unwrap().push(head);
                        if to.write_all(&reply(&path)).is_err() {
                            return;
                        }
                    }
                });
            }
        });
        (port, asked)
    }

    fn page(status: &str, headers: &str, body: &[u8]) -> Vec<u8> {
        let head = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\n{headers}\r\n", body.len());
        [head.as_bytes(), body].concat()
    }

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("radplayer-web-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn packed(data: &[u8]) -> Vec<u8> {
        let mut gz = flate2::write::GzEncoder::new(vec![], flate2::Compression::fast());
        gz.write_all(data).unwrap();
        gz.finish().unwrap()
    }

    #[test]
    fn many_files_come_over_a_few_connections() {
        let (port, asked) = server(|path| page("200 OK", "Set-Cookie: who=you\r\n", path.as_bytes()));
        let folder = folder("many");
        let web = Web::new("127.0.0.1", port, false, 4).unwrap();
        let all: Vec<_> = (0..40).map(|i| (format!("/{i}.dat"), folder.join(i.to_string()))).collect();
        let traffic = Traffic::default();
        web.get(&all[..20], &traffic);
        web.get(&all[20..], &traffic);
        assert_eq!(traffic.done.load(Ordering::Relaxed), 40);
        assert!(all.iter().all(|(path, to)| std::fs::read(to).unwrap() == path.as_bytes()));
        assert!(asked.connections.load(Ordering::Relaxed) <= 4);
        // and nothing is told about anyone
        let requests = asked.requests.lock().unwrap();
        assert_eq!(requests.len(), 40);
        for r in requests.iter() {
            let mut names: Vec<_> = r[1..].iter().map(|l| l.split(':').next().unwrap()).collect();
            names.sort_unstable();
            assert_eq!(names, ["Accept-Encoding", "Connection", "Host", "User-Agent"]);
            assert!(r.contains(&"User-Agent: RadPlayer".into()));
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn replies_are_unpacked_up_to_a_limit() {
        let zip = "Content-Encoding: gzip\r\n";
        let long = packed(&vec![0; MAX_GROUP + 1]);
        let (port, _) = server(move |path| match path {
            "/packed" => page("200 OK", zip, &packed(b"some data")),
            "/long" => page("200 OK", zip, &long),
            "/moved" => page("302 Found", "Location: /packed\r\n", b""),
            _ => page("404 Not Found", "", b"nothing"),
        });
        let folder = folder("packed");
        let web = Web::new("127.0.0.1", port, false, 8).unwrap();
        let all = ["packed", "long", "moved", "none"].map(|n| (format!("/{n}"), folder.join(n)));
        let traffic = Traffic::default();
        web.get(&all, &traffic);
        let got = all.each_ref().map(|a| std::fs::read(&a.1).ok());
        assert_eq!(got, [Some(b"some data".to_vec()), None, Some(b"some data".to_vec()), None]);
        assert_eq!(traffic.done.load(Ordering::Relaxed), 4, "those that failed are done too");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_busy_site_is_asked_again_after_a_while() {
        let times = AtomicUsize::new(0);
        let (port, asked) = server(move |path| match path {
            "/soon" if times.fetch_add(1, Ordering::Relaxed) == 0 => page("503 Service Unavailable", "Retry-After: 1\r\n", b"busy"),
            "/soon" => page("200 OK", "", b"here"),
            "/never" => page("503 Service Unavailable", "", b"busy"),
            _ => page("429 Too Many Requests", "Retry-After: 3600\r\n", b"busy"),
        });
        let folder = folder("busy");
        let web = Web::new("127.0.0.1", port, false, 8).unwrap();
        let get = |name: &str| {
            let t = Instant::now();
            web.get(&[(format!("/{name}"), folder.join(name))], &Traffic::default());
            let asked = std::mem::take(&mut *asked.requests.lock().unwrap()).len();
            (std::fs::read(folder.join(name)).ok(), asked, t.elapsed() >= Duration::from_secs(1))
        };
        assert_eq!(get("soon"), (Some(b"here".to_vec()), 2, true));
        assert_eq!(get("never"), (None, 3, true));
        assert_eq!(get("tomorrow"), (None, 1, false));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn downloads_stop_when_theyre_not_needed() {
        // half of one, and then nothing
        let (port, asked) = server(|_| b"HTTP/1.1 200 OK\r\nContent-Length: 8\r\n\r\nhalf".to_vec());
        let folder = folder("stop");
        let web = Web::new("127.0.0.1", port, false, 2).unwrap();
        let all: Vec<_> = (0..10).map(|i| (format!("/{i}"), folder.join(i.to_string()))).collect();
        let traffic = Arc::new(Traffic::default());
        let (stop, log) = (traffic.clone(), asked.clone());
        let stopped = std::thread::spawn(move || {
            while log.requests.lock().unwrap().len() < 2 {
                std::thread::sleep(Duration::from_millis(1));
            }
            std::thread::sleep(Duration::from_millis(50));
            stop.closed.store(true, Ordering::Relaxed);
            Instant::now()
        });
        web.get(&all, &traffic);
        assert!(stopped.join().unwrap().elapsed() < Duration::from_secs(1));
        assert_eq!(asked.requests.lock().unwrap().len(), 2);
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
