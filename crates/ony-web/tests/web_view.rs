// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The web view against a local server: HTTPS with a self-signed certificate, and plain
//! HTTP. WKWebView and WebView2 only work on the thread that turns their run loop (the main
//! thread on macOS, a COM single-threaded apartment on Windows), so this test is its own
//! `main` (`harness = false`) and turns that loop itself.

#[cfg(not(any(target_os = "macos", windows)))]
fn main() {}

#[cfg(any(target_os = "macos", windows))]
fn main() {
    web::run();
}

#[cfg(any(target_os = "macos", windows))]
mod web {
    use std::cell::RefCell;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::rc::Rc;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use base64::Engine;
    use ony_web::{CertificateQuestion, Event, Logon, Storage, WebView};

    const USER: &str = "alice";
    const PASSWORD: &str = "s3cr\"et <&>";

    const LOGON_PAGE: &str = r#"<!doctype html><html><head><title>Ony test page</title></head><body>
<form><input id="u" name="username" type="text"><input id="p" type="password"><button>Log on</button></form>
</body></html>"#;

    /// Answers one request: "/" the logon page, "/basic" a page behind HTTP Basic,
    /// "/to/<port>" a redirect to the HTTPS server on that port under the name localhost, and
    /// "/picture/<port>" a page with a picture from it.
    fn respond(stream: &mut dyn ReadWrite) {
        let mut reader = BufReader::new(&mut *stream);
        let mut first = String::new();
        if reader.read_line(&mut first).is_err() {
            return;
        }
        let mut authorization = None;
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                break;
            }
            if let Some((name, value)) = line.split_once(':') {
                if name.eq_ignore_ascii_case("authorization") {
                    authorization = Some(value.trim().to_owned());
                }
            }
        }
        drop(reader);
        let path = first.split_whitespace().nth(1).unwrap_or("/").to_owned();
        let expected =
            format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("{USER}:{PASSWORD}")));
        let (status, extra, body) = match path.as_str() {
            "/" => ("200 OK", "", LOGON_PAGE.to_owned()),
            "/basic" if authorization.as_deref() == Some(expected.as_str()) => {
                ("200 OK", "", "<html><head><title>Basic ok</title></head></html>".to_owned())
            }
            "/basic" => (
                "401 Unauthorized",
                "WWW-Authenticate: Basic realm=\"ony\"\r\n",
                "<html><head><title>Unauthorized</title></head></html>".to_owned(),
            ),
            p if p.starts_with("/to/") => {
                let port = &p["/to/".len()..];
                return reply(stream, "302 Found", &format!("Location: https://localhost:{port}/\r\n"), "");
            }
            p if p.starts_with("/picture/") => {
                let port = &p["/picture/".len()..];
                (
                    "200 OK",
                    "",
                    format!(
                        "<html><head><title>Picture</title></head><body><img src=\"https://localhost:{port}/logo.png\"></body></html>"
                    ),
                )
            }
            _ => ("404 Not Found", "", String::new()),
        };
        reply(stream, status, extra, &body);
    }

    fn reply(stream: &mut dyn ReadWrite, status: &str, extra: &str, body: &str) {
        let response = format!(
            "HTTP/1.1 {status}\r\n{extra}Content-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = stream.write_all(response.as_bytes());
        let _ = stream.flush();
    }

    trait ReadWrite: Read + Write {}
    impl<T: Read + Write> ReadWrite for T {}

    /// A server on 127.0.0.1; with `tls`, under a new self-signed certificate, whose DER
    /// form is returned.
    fn serve(tls: bool) -> (u16, Option<Vec<u8>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (config, der) = if tls {
            let cert =
                rcgen::generate_simple_self_signed(vec!["127.0.0.1".to_owned(), "localhost".to_owned()]).unwrap();
            let der = cert.cert.der().to_vec();
            let key = rustls::pki_types::PrivateKeyDer::try_from(cert.key_pair.serialize_der()).unwrap();
            // ring's provider, deprecated for having no post-quantum key exchange, which a
            // test server on 127.0.0.1 has no need of; aws-lc-rs would add a C build.
            #[allow(deprecated)]
            let provider = rustls::crypto::ring::default_provider();
            let config = rustls::ServerConfig::builder_with_provider(Arc::new(provider))
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_no_client_auth()
                .with_single_cert(vec![cert.cert.der().clone()], key)
                .unwrap();
            (Some(Arc::new(config)), Some(der))
        } else {
            (None, None)
        };
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let config = config.clone();
                std::thread::spawn(move || {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
                    match config {
                        Some(config) => {
                            let Ok(conn) = rustls::ServerConnection::new(config) else { return };
                            let mut tls = rustls::StreamOwned::new(conn, stream);
                            respond(&mut tls);
                            tls.conn.send_close_notify();
                            let _ = tls.flush();
                        }
                        None => respond(&mut { stream } as &mut TcpStream),
                    }
                });
            }
        });
        (port, der)
    }

    /// Turns the thread's run loop until `done`, or for `limit`.
    fn spin_until(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
        let start = Instant::now();
        while start.elapsed() < limit {
            if done() {
                return true;
            }
            turn_run_loop();
        }
        done()
    }

    /// About 20 ms of the main run loop.
    #[cfg(target_os = "macos")]
    fn turn_run_loop() {
        use objc2_foundation::{NSDate, NSDefaultRunLoopMode, NSRunLoop};
        // SAFETY: on the main thread, with Foundation's own mode.
        unsafe {
            NSRunLoop::currentRunLoop()
                .runMode_beforeDate(NSDefaultRunLoopMode, &NSDate::dateWithTimeIntervalSinceNow(0.02));
        }
    }

    /// The thread's messages, waiting up to 20 ms for the first: WebView2 answers through them.
    #[cfg(windows)]
    fn turn_run_loop() {
        use windows::Win32::UI::WindowsAndMessaging::{
            DispatchMessageW, MsgWaitForMultipleObjects, PeekMessageW, TranslateMessage, MSG, PM_REMOVE, QS_ALLINPUT,
        };
        // SAFETY: the thread's own message queue.
        unsafe {
            MsgWaitForMultipleObjects(None, false, 20, QS_ALLINPUT);
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }

    #[derive(Default)]
    struct Heard {
        questions: Vec<CertificateQuestion>,
        failures: Vec<String>,
        asked: usize,
    }

    fn web_view(url: &str, host: &str) -> (WebView, Rc<RefCell<Heard>>) {
        web_view_in(url, host, Storage::Private)
    }

    fn web_view_in(url: &str, host: &str, storage: Storage) -> (WebView, Rc<RefCell<Heard>>) {
        let heard = Rc::new(RefCell::new(Heard::default()));
        let sink = heard.clone();
        let logon = Logon { host: host.to_owned(), user: USER.to_owned(), password: PASSWORD.to_owned() };
        let view = WebView::new(url, logon, storage, move |event| match event {
            Event::Certificate(q) => {
                let mut h = sink.borrow_mut();
                h.asked += 1;
                h.questions.push(q);
            }
            Event::Failed(why) => sink.borrow_mut().failures.push(why),
            Event::Started | Event::Changed | Event::Key(_) => {}
        })
        .expect("a web view on the main thread");
        (view, heard)
    }

    /// Runs `script` in the page and waits for its result.
    fn evaluate(view: &WebView, script: &str) -> Option<String> {
        let result = Rc::new(RefCell::new(None));
        let sink = result.clone();
        view.evaluate(script, move |r| *sink.borrow_mut() = Some(r));
        spin_until(Duration::from_secs(10), || result.borrow().is_some());
        let r = result.borrow_mut().take();
        r.flatten()
    }

    fn check(name: &str, ok: bool, detail: impl std::fmt::Debug) {
        if ok {
            println!("test {name} ... ok");
        } else {
            println!("test {name} ... FAILED: {detail:?}");
            std::process::exit(1);
        }
    }

    pub fn run() {
        let (tls_port, der) = serve(true);
        let fingerprint = ony_web::fingerprint(&der.unwrap());
        let (http_port, _) = serve(false);
        let wait = Duration::from_secs(20);

        // The connection's own host: asked once, by the certificate's SHA-256.
        // A file's own website data store, as a connection from a file has.
        let store = Storage::Persistent(ony_web::data_store_id("ony-web test"));
        let (view, heard) = web_view_in(&format!("https://127.0.0.1:{tls_port}/"), "127.0.0.1", store);
        let asked = spin_until(wait, || !heard.borrow().questions.is_empty());
        let first = heard.borrow_mut().questions.pop();
        check(
            "a_self_signed_certificate_on_the_connections_host_is_asked_about_by_its_fingerprint",
            asked && first.as_ref().is_some_and(|q| q.host == "127.0.0.1" && q.fingerprint == fingerprint),
            first.as_ref().map(|q| (&q.host, &q.fingerprint)),
        );
        first.unwrap().answer(true);
        // Trusted: any later question for the same certificate is answered as the app does.
        let loaded = spin_until(wait, || {
            for q in heard.borrow_mut().questions.drain(..) {
                let same = q.fingerprint == fingerprint;
                q.answer(same);
            }
            view.title().as_deref() == Some("Ony test page") && !view.is_loading()
        });
        check("the_page_loads_once_trusted", loaded, (view.title(), &heard.borrow().failures));

        // The logon form gets the connection's user name and password, quotes and all.
        let script = "document.getElementById('u').value + '|' + document.getElementById('p').value";
        let wanted = format!("{USER}|{PASSWORD}");
        let mut filled = None;
        spin_until(wait, || {
            filled = evaluate(&view, script);
            filled.as_deref() == Some(wanted.as_str())
        });
        check(
            "the_logon_form_is_filled_in_on_the_connections_host",
            filled.as_deref() == Some(wanted.as_str()),
            &filled,
        );

        // HTTP Basic: answered with the connection's credentials.
        view.load(&format!("https://127.0.0.1:{tls_port}/basic"));
        let basic = spin_until(wait, || {
            for q in heard.borrow_mut().questions.drain(..) {
                let same = q.fingerprint == fingerprint;
                q.answer(same);
            }
            view.title().as_deref() == Some("Basic ok")
        });
        check("http_basic_gets_the_connections_credentials", basic, view.title());
        check("history_goes_back", view.can_go_back() && !view.can_go_forward(), ());
        drop(view);

        // A redirect to another name, as vCenter sends an address to its full name: the page
        // itself is on that host now, so its certificate is asked about, under that host.
        let (moved, heard) = web_view(&format!("http://127.0.0.1:{http_port}/to/{tls_port}"), "127.0.0.1");
        let asked = spin_until(wait, || !heard.borrow().questions.is_empty() || !heard.borrow().failures.is_empty());
        let question = heard.borrow_mut().questions.pop();
        check(
            "a_page_redirected_to_another_host_asks_about_that_hosts_certificate",
            asked && question.as_ref().is_some_and(|q| q.host == "localhost" && q.fingerprint == fingerprint),
            (question.as_ref().map(|q| (&q.host, &q.fingerprint)), &heard.borrow().failures),
        );
        question.unwrap().answer(true);
        let loaded = spin_until(wait, || moved.title().as_deref() == Some("Ony test page") && !moved.is_loading());
        check("the_redirected_page_loads_once_trusted", loaded, (moved.title(), &heard.borrow().failures));
        drop(moved);

        // A picture from another host, on a page of the connection's own: no question, and
        // the system's checks alone, so it does not load.
        let (pictured, heard) = web_view(&format!("http://127.0.0.1:{http_port}/picture/{tls_port}"), "127.0.0.1");
        spin_until(wait, || pictured.title().as_deref() == Some("Picture") && !pictured.is_loading());
        spin_until(Duration::from_secs(2), || false);
        let width = evaluate(&pictured, "String(document.images[0].naturalWidth)");
        check(
            "a_picture_from_another_host_gets_the_systems_checks_alone",
            heard.borrow().asked == 0
                && pictured.title().as_deref() == Some("Picture")
                && width.as_deref() == Some("0"),
            (heard.borrow().asked, pictured.title(), &width),
        );
        drop(pictured);

        // A question dropped unanswered refuses the certificate.
        let (refused, heard) = web_view(&format!("https://127.0.0.1:{tls_port}/"), "127.0.0.1");
        spin_until(wait, || !heard.borrow().questions.is_empty());
        heard.borrow_mut().questions.clear();
        spin_until(Duration::from_secs(2), || false);
        check("a_refused_certificate_loads_nothing", refused.title().is_none(), refused.title());
        drop(refused);

        // Plain HTTP on 127.0.0.1 for a connection to another host: its credentials are not
        // given, neither to the form nor to HTTP Basic.
        let (stranger, _heard) = web_view(&format!("http://127.0.0.1:{http_port}/"), "router.example");
        spin_until(wait, || stranger.title().as_deref() == Some("Ony test page") && !stranger.is_loading());
        spin_until(Duration::from_secs(2), || false);
        let fields = evaluate(&stranger, script);
        check("another_hosts_form_is_left_empty", fields.as_deref() == Some("|"), &fields);
        stranger.load(&format!("http://127.0.0.1:{http_port}/basic"));
        spin_until(wait, || stranger.title().as_deref() == Some("Unauthorized"));
        check(
            "another_hosts_http_logon_is_not_answered",
            stranger.title().as_deref() == Some("Unauthorized"),
            stranger.title(),
        );

        println!("\ntest result: ok. 11 passed; 0 failed");
    }
}
