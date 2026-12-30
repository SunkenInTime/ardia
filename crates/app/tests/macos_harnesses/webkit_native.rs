pub(crate) fn run() {
    std::process::exit(macos::run());
}

pub(crate) use macos::let_a_rules_helper_die;

mod macos {
    use std::collections::HashSet;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use app::webkit::page::{self, PageSpec};
    use app::webkit::page_events::PageEvent;
    use app::webkit::{
        WebKitEvent, WebKitNavigation, content_rules, downloads, file_panel, services,
        site_settings,
    };
    use engine::{ArmedPanel, Rgba};
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject, ClassBuilder, NSObject, NSObjectProtocol};
    use objc2::{ClassType, MainThreadMarker, MainThreadOnly, class, define_class, msg_send, sel};
    use objc2_app_kit::NSView;
    use objc2_foundation::{NSArray, NSPoint, NSRect, NSSize, NSString};
    use objc2_web_kit::{
        WKPreferences, WKUserContentController, WKUserScript, WKUserScriptInjectionTime, WKWebView,
        WKWebViewConfiguration, WKWebpagePreferences,
    };
    use serde_json::Value;
    use state::TabId;
    use state::settled::Settled;

    use crate::common::native::{Run, pump, pump_until as wait};

    fn fake_native_view_container_class() -> &'static AnyClass {
        AnyClass::get(c"GPUINativeViewContainer").unwrap_or_else(|| {
            ClassBuilder::new(c"GPUINativeViewContainer", class!(NSView))
                .expect("register GPUINativeViewContainer")
                .register()
        })
    }

    type Seen = Arc<Mutex<Vec<(TabId, WebKitEvent)>>>;

    const INDEX: &str = r#"<!doctype html><html><head><title>Native test</title>
<link rel="icon" href="/icon.png">
</head><body>
<p>needle one needle two needle three</p>
<form action="/login" method="post"><input name="user" value="me"><input type="password" name="pass"></form>
<img src="/blocked-by-rules.png?for=PAGE"><img src="/allowed.png?for=PAGE">
<script>setTimeout(() => window.open("/popup"), 50);</script>
</body></html>"#;

    const UPLOAD: &str = r#"<!doctype html><title>upload</title><input id="one" type="file" accept="image/*,.txt"><input id="many" type="file" multiple>
<script>for (const field of document.querySelectorAll("input")) field.addEventListener("change", () => { document.body.dataset[field.id] = [...field.files].map((f) => f.name).join(","); });</script>"#;
    const THEME: &str = r##"<!doctype html><html><head><title>Theme removal</title><meta name="theme-color" content="#2E86DE"></head><body style="margin:0;background:#1E5A3C;min-height:1000px">Theme removal</body></html>"##;
    const LONG_PROMPT: &str = r#"<!doctype html><title>long-prompt</title><script>addEventListener("load", () => setTimeout(() => { const value = "https://example.com/" + "reading-list/".repeat(12) + "end"; const kept = prompt("Edit Pinned Page", value) === value; const cancelled = prompt("Edit Pinned Page", value) === null; document.title = kept && cancelled ? "prompt-kept-then-cancelled" : "prompt-mismatch"; }, 0));</script>"#;
    const PICKER: &str = include_str!("../../assets/content_blocker/element_picker.js");

    fn picker_page() -> String {
        let nested = |depth: usize, inner: &str| {
            format!("{}{inner}{}", "<div>".repeat(depth), "</div>".repeat(depth))
        };
        format!(
            "<!doctype html><title>picker</title><body style=\"margin:0\"><main><div id=\"plain\">plain id</div><div class=\"card\">first card</div>{}{}{}{}<p>tail</p></main></body>",
            nested(14, "<span class=\"leaf-x\">deep leaf</span>"),
            nested(14, "<span>deep anonymous</span>"),
            nested(40, "<span>too deep</span>"),
            nested(40, "<span>too deep</span>"),
        )
    }

    static HELD_OPEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
    static HOLD_RESTORED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

    struct Server {
        port: u16,
        requests: Mutex<HashSet<String>>,
        pending: Mutex<Option<TcpStream>>,
        pending_requests: std::sync::atomic::AtomicUsize,
    }

    const VIDEOS: &str = r#"<!doctype html><title>videos</title><style>body{margin:0}a,button{position:absolute;top:0;height:200px;width:200px}button{left:200px}</style>
<a id=link href="/videos?v=1">a video</a><button id=play>Play</button><div id=watched><template shadowrootmode=open></template></div><script>
const wav = new Uint8Array(44 + 80000).fill(128), view = new DataView(wav.buffer);
[[0, "RIFF"], [8, "WAVEfmt "], [36, "data"]].forEach(([at, text]) => [...text].forEach((c, i) => view.setUint8(at + i, c.charCodeAt(0))));
[[4, 80036], [16, 16], [24, 8000], [28, 8000], [40, 80000]].forEach(([at, n]) => view.setUint32(at, n, true));
[[20, 1], [22, 1], [32, 1], [34, 8]].forEach(([at, n]) => view.setUint16(at, n, true));
const sound = new Blob([wav], { type: "audio/wav" });
const kind = location.hash.slice(1);
const leaks = () => (document.body.dataset.leaked = 1);
for (const type of ["ardia:shadow-line", "ardia:shadow-probe", "ardia:shadow-root"]) addEventListener(type, leaks, true);
document.dispatchEvent(new Event("ardia:shadow-ask"));
const watcher = new MutationObserver(() => {});
watcher.observe(watched.shadowRoot, { childList: true });
watched.attachShadow({ mode: "open" });
for (const { addedNodes } of watcher.takeRecords()) for (const one of addedNodes) for (const type of ["ardia:shadow-probe", "ardia:shadow-root"]) one.addEventListener(type, leaks);
const home = kind === "closed" || kind === "hurried" ? document.body.appendChild(document.createElement("div")).attachShadow({ mode: "closed" }) : document.body;
const player = new Audio();
player.loop = true;
player.onplay = player.onplaying = player.onpause = () => (document.body.dataset.playing = !player.paused);
if (kind === "sources") {
  player.preload = "none";
  for (const src of ["/missing.wav", URL.createObjectURL(sound)]) player.append(Object.assign(document.createElement("source"), { src, type: "audio/wav" }));
}
if (kind === "framedknown") {
  player.play().catch(() => {});
  player.pause();
}
home.append(player);
const opener = kind === "hurried" || kind.startsWith("framed") ? document.createElement("div") : link;
if (kind === "hurried") addEventListener("pointerdown", () => { for (const id of [8, 9]) history.pushState(null, "", "/videos?v=" + id); }, { capture: true, once: true });
opener.style.cssText = "position:absolute;top:0;left:0;height:200px;width:200px";
home.append(opener);
if (kind.startsWith("framed")) {
  const host = document.createElement("div");
  host.attachShadow({ mode: "closed" }).append(opener, ...(kind === "framed" ? [] : [player]));
  const frame = document.body.appendChild(document.createElement("iframe"));
  frame.style.cssText = "position:absolute;top:0;left:0;height:200px;width:200px;border:0";
  frame.contentDocument.body.append(host);
}
const resume = () => {
  for (const id of [3, 4]) history.pushState(null, "", "/videos?v=" + id);
  player.pause();
  setTimeout(() => {
    player.play().catch(() => {});
    document.body.dataset.resumed = 1;
  }, 300);
};
const open = (id) => {
  history.pushState(null, "", "/videos?v=" + id);
  player.src = URL.createObjectURL(sound);
  player.play().catch(() => {});
  document.body.dataset.opened = id;
};
opener.onclick = (e) => { e.preventDefault(); open(1); };
play.onclick = () => { player.play(); document.body.dataset.pressed = 1; };
new MutationObserver(() => setTimeout(() => open(2), 5500)).observe(document.body, { attributeFilter: ["data-next"] });
new MutationObserver(resume).observe(document.body, { attributeFilter: ["data-resume"] });
</script>"#;

    fn respond(mut stream: TcpStream, server: &Server) {
        let mut reader = BufReader::new(match stream.try_clone() {
            Ok(s) => s,
            Err(_) => return,
        });
        let mut line = String::new();
        if reader.read_line(&mut line).is_err() {
            return;
        }
        let mut length = 0usize;
        loop {
            let mut header = String::new();
            if reader.read_line(&mut header).unwrap_or(0) == 0 || header == "\r\n" {
                break;
            }
            if let Some(v) = header.to_ascii_lowercase().strip_prefix("content-length:") {
                length = v.trim().parse().unwrap_or(0);
            }
        }
        let mut body = vec![0u8; length];
        let _ = reader.read_exact(&mut body);
        let path = line.split_whitespace().nth(1).unwrap_or("/").to_owned();
        if path == "/pending" {
            server
                .pending_requests
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            *server.pending.lock().expect("pending request") = Some(stream);
            return;
        }
        if path == "/to-pending" {
            let _ = stream.write_all(
                b"HTTP/1.1 302 Found\r\nLocation: /pending\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            );
            return;
        }
        if let Ok(mut seen) = server.requests.lock() {
            seen.insert(path.clone());
        }
        if path == "/held" {
            let deadline = Instant::now() + Duration::from_secs(30);
            while HELD_OPEN.load(std::sync::atomic::Ordering::SeqCst) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        let other_site = format!("Location: http://localhost:{}/pending\r\n", server.port);
        if path == "/restored-held" && HOLD_RESTORED.load(std::sync::atomic::Ordering::SeqCst) {
            *server.pending.lock().expect("held restore") = Some(stream);
            return;
        }
        let (status, kind, extra, content): (&str, &str, &str, Vec<u8>) = match path.as_str() {
            "/to-other-site" => ("302 Found", "text/plain", other_site.as_str(), Vec::new()),
            "/" | "/again" | "/third" | "/held" | "/restored-waits" | "/restored-closed" => {
                ("200 OK", "text/html", "", INDEX.replace("PAGE", &path).into_bytes())
            }
            "/hsts" => (
                "200 OK",
                "text/html",
                "Strict-Transport-Security: max-age=60\r\n",
                b"<title>hsts</title>".to_vec(),
            ),
            "/download" => (
                "200 OK",
                "text/plain",
                "Content-Disposition: attachment; filename=\"native.txt\"\r\n",
                b"downloaded bytes".to_vec(),
            ),
            "/dialogs" => (
                "200 OK",
                "text/html",
                "",
                b"<title>dialogs</title><script>alert('a'); confirm('b'); prompt('c', 'd');</script>"
                    .to_vec(),
            ),
            "/long-prompt" => ("200 OK", "text/html", "", LONG_PROMPT.as_bytes().to_vec()),
            "/media" | "/media?reload" => (
                "200 OK",
                "text/html",
                "",
                b"<title>media</title><audio id=a src=\"/silence.wav\" muted></audio>".to_vec(),
            ),
            "/cookie" => (
                "200 OK",
                "text/html",
                "Set-Cookie: native=1; Path=/\r\n",
                b"<title>cookie</title>".to_vec(),
            ),
            "/strict" => ("200 OK", "text/html", "", b"<title>strict</title>".to_vec()),
            "/restored-held" => (
                "200 OK",
                "text/html",
                "Cache-Control: no-store\r\n",
                b"<title>restored-held</title>".to_vec(),
            ),
            "/popper" => (
                "200 OK",
                "text/html",
                "",
                b"<title>popper</title><script>window.open(\"/popup\");</script>".to_vec(),
            ),
            "/upload" | "/upload?again" => ("200 OK", "text/html", "", UPLOAD.as_bytes().to_vec()),
            "/theme" => ("200 OK", "text/html", "", THEME.as_bytes().to_vec()),
            "/videos" => ("200 OK", "text/html", "", VIDEOS.as_bytes().to_vec()),
            "/picker" => ("200 OK", "text/html", "", picker_page().into_bytes()),
            "/popup" | "/allowed-popup" => ("200 OK", "text/html", "", b"<title>popup</title>".to_vec()),
            "/cookie-popper" => (
                "200 OK",
                "text/html",
                "",
                b"<title>cookie-popper</title><script>window.open(location.protocol + \"//localhost:\" + location.port + \"/allowed-popup\");</script>".to_vec(),
            ),
            "/opener" => (
                "200 OK",
                "text/html",
                "",
                b"<title>opener</title><script>const w = window.open(\"about:blank\"); setTimeout(() => { try { w.close(); } catch (e) {} }, 300);</script>".to_vec(),
            ),
            _ => ("404 Not Found", "text/plain", "", b"missing".to_vec()),
        };
        let head = format!(
            "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n{extra}Connection: close\r\n\r\n",
            content.len()
        );
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(&content);
    }

    fn closed_port_url() -> Option<String> {
        let listener = TcpListener::bind("127.0.0.1:0").ok()?;
        let port = listener.local_addr().ok()?.port();
        drop(listener);
        Some(format!("http://127.0.0.1:{port}/"))
    }

    fn serve() -> Option<Arc<Server>> {
        let listener = TcpListener::bind("127.0.0.1:0").ok()?;
        let server = Arc::new(Server {
            port: listener.local_addr().ok()?.port(),
            requests: Mutex::default(),
            pending: Mutex::default(),
            pending_requests: std::sync::atomic::AtomicUsize::new(0),
        });
        let serving = server.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let server = serving.clone();
                std::thread::spawn(move || respond(stream, &server));
            }
        });
        Some(server)
    }

    fn any(seen: &Seen, test: impl Fn(&WebKitEvent) -> bool) -> bool {
        seen.lock()
            .is_ok_and(|events| events.iter().any(|(_, e)| test(e)))
    }

    fn deflate(text: &str) -> Vec<u8> {
        let mut encoder =
            flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        let _ = encoder.write_all(text.as_bytes());
        encoder.finish().unwrap_or_default()
    }

    const HELPERS_UNTIL_ONE_DIES: &str = "helpers-until-one-dies";
    const HELPERS_STORE_NOTHING: &str = "helpers-store-nothing";
    const EVERY_HELPER_DIES: &str = "every-helper-dies";
    const HELPERS_WAIT: &str = "helpers-wait";
    const A_HELPER_WAITS: &str = "a-helper-waits";

    fn die_on_the_first_list() -> ! {
        let mut out = std::io::stdout();
        let _ = out.write_all(b"R\x01").and_then(|()| out.flush());
        let _ = std::io::stdin().read(&mut [0]);
        std::process::exit(1);
    }

    fn claim_every_list() -> std::io::Result<()> {
        let (mut asked, mut out) = (std::io::stdin().lock(), std::io::stdout());
        out.write_all(b"R\x01")?;
        out.flush()?;
        loop {
            for _ in ["name", "json"] {
                let mut size = [0; 8];
                asked.read_exact(&mut size)?;
                let size = u64::from_le_bytes(size);
                std::io::copy(&mut asked.by_ref().take(size), &mut std::io::sink())?;
            }
            out.write_all(&[0])?;
            out.flush()?;
        }
    }

    pub(crate) fn let_a_rules_helper_die() {
        let mut args = std::env::args_os();
        if args.next().as_deref() != Some("ardia-content-rules".as_ref()) {
            return;
        }
        let Some(base) = args
            .next()
            .and_then(|store| Some(Path::new(&store).parent()?.to_path_buf()))
        else {
            return;
        };
        if base.join(HELPERS_STORE_NOTHING).exists() {
            let _ = claim_every_list();
            std::process::exit(0);
        }
        let wait = base.join(HELPERS_WAIT);
        while let Ok(text) = std::fs::read_to_string(&wait) {
            if let Ok(more @ 1..) = text.parse::<u32>() {
                let _ = std::fs::write(&wait, (more - 1).to_string());
                break;
            }
            let _ = std::fs::write(base.join(A_HELPER_WAITS), "");
            std::thread::sleep(Duration::from_millis(20));
        }
        if base.join(EVERY_HELPER_DIES).exists() {
            die_on_the_first_list();
        }
        let file = base.join(HELPERS_UNTIL_ONE_DIES);
        let left = std::fs::read_to_string(&file)
            .ok()
            .and_then(|text| text.parse::<u32>().ok());
        match left {
            None => {}
            Some(0) => {
                let _ = std::fs::remove_file(&file);
                die_on_the_first_list();
            }
            Some(more) => {
                let _ = std::fs::write(&file, (more - 1).to_string());
            }
        }
    }

    fn tell_helpers(name: &str, text: &str) -> PathBuf {
        let base = std::env::temp_dir()
            .join(format!("ardia-webkit-native-{}", std::process::id()))
            .join(content_rules::FOLDER);
        let _ = std::fs::create_dir_all(&base);
        let file = base.join(name);
        let _ = std::fs::write(&file, text);
        file
    }

    fn a_helper_dies_after(others: u32) -> PathBuf {
        tell_helpers(HELPERS_UNTIL_ONE_DIES, &others.to_string())
    }

    fn block(pattern: &str) -> Value {
        serde_json::json!({
            "priority": 10,
            "json": format!(
                r#"{{"action":{{"type":"block"}},"trigger":{{"url-filter":"{pattern}"}}}}"#
            ),
        })
    }

    fn a_list_that_does_not_load_costs_no_filter(run: &mut Run, _base: &str) {
        let settled = wait(20, || {
            let rules = content_rules::state();
            rules["loading"].is_null() && rules["lists"].as_u64() == Some(1)
        });
        let before = content_rules::state();
        let claim = tell_helpers(HELPERS_STORE_NOTHING, "");
        let filters = serde_json::json!({
            "digest": "nativeclaim",
            "network": [block("good-three"), block("good-four")],
        });
        if let Ok(filters) = serde_json::from_value(filters) {
            content_rules::use_user_filters(filters);
        }
        let loaded = wait(20, || {
            let rules = content_rules::state();
            rules["loading"].is_null() && rules["key"] != before["key"]
        });
        let after = content_rules::state();
        run.check(
            "a compiled list that doesn't load is compiled in the app and costs no filter",
            settled
                && loaded
                && after["error"].is_null()
                && after["lists"].as_u64() >= Some(1)
                && after["helperLists"].as_u64() > before["helperLists"].as_u64()
                && wait(5, || {
                    !claim
                        .with_file_name(content_rules::compile_guard::MARKER_FILE)
                        .exists()
                }),
        );
        let _ = std::fs::remove_file(claim);
        content_rules::user_filters_text(String::new());
        let _ = wait(10, || {
            let rules = content_rules::state();
            rules["loading"].is_null() && rules["key"] != after["key"]
        });
    }

    fn a_note_in_somebodys_filters_compiles_no_list(run: &mut Run, _base: &str) {
        let use_filters = |digest: &str, patterns: &[&str]| {
            let network: Vec<Value> = patterns.iter().map(|pattern| block(pattern)).collect();
            let filters = serde_json::json!({ "digest": digest, "network": network });
            if let Ok(filters) = serde_json::from_value(filters) {
                content_rules::use_user_filters(filters);
            }
        };
        let before = content_rules::state();
        use_filters("nativenote-1", &["good-eight"]);
        let compiled = wait(20, || {
            let rules = content_rules::state();
            rules["loading"].is_null() && rules["key"] != before["key"]
        });
        let first = content_rules::state();
        let unchanged = |now: &Value| {
            now["loading"].is_null()
                && ["key", "lists", "helperLists", "error"]
                    .iter()
                    .all(|field| now[field] == first[field])
        };
        use_filters("nativenote-2", &["good-eight"]);
        let compiled_again = wait(2, || !unchanged(&content_rules::state()));
        run.check(
            "a note in somebody's own filters compiles no list",
            compiled && !compiled_again,
        );
        let waiting = tell_helpers(HELPERS_WAIT, "1");
        let searching = waiting.with_file_name(A_HELPER_WAITS);
        let _ = std::fs::remove_file(&searching);
        use_filters("nativenote-3", &["good-eight", "(refused"]);
        let started = wait(10, || searching.exists());
        use_filters("nativenote-4", &["good-eight", "(refused"]);
        let _ = std::fs::remove_file(&waiting);
        let rejected = waiting.with_file_name("user-filters-rejected.json");
        let told = wait(20, || {
            content_rules::state()["loading"].is_null()
                && std::fs::read_to_string(&rejected).is_ok_and(|text| {
                    text.contains("nativenote-4")
                        && text.contains("(refused")
                        && !text.contains("good-")
                })
        });
        let after = content_rules::state();
        run.check(
            "a note typed during the search for a refused filter still leaves only that filter out",
            started && told && after["key"] == first["key"] && after["lists"] == first["lists"],
        );
        use_filters("nativenote-5", &["good-eight", "(refused"]);
        run.check(
            "a later note tries the refused filter once more and leaves it out again",
            wait(20, || {
                let now = content_rules::state();
                now["loading"].is_null()
                    && now["key"] == first["key"]
                    && now["error"].is_string()
                    && std::fs::read_to_string(&rejected)
                        .is_ok_and(|text| text.contains("nativenote-5"))
            }),
        );
        use_filters("nativenote-6", &["good-eight"]);
        run.check(
            "without the refused filter the rules in use stay and its message goes",
            wait(5, || {
                let now = content_rules::state();
                now["key"] == first["key"] && now["error"].is_null()
            }),
        );
        content_rules::use_user_filters(Default::default());
        let _ = wait(10, || content_rules::state()["loading"].is_null());
    }

    fn helpers_that_keep_dying_leave_the_next_start_free_to_compile(run: &mut Run, _base: &str) {
        let settled = wait(20, || {
            let rules = content_rules::state();
            rules["loading"].is_null() && rules["lists"].as_u64() >= Some(1)
        });
        let before = content_rules::state();
        let dying = tell_helpers(EVERY_HELPER_DIES, "");
        let filters = serde_json::json!({
            "digest": "nativedying",
            "network": [block("good-five")],
        });
        if let Ok(filters) = serde_json::from_value(filters) {
            content_rules::use_user_filters(filters);
        }
        let gave_up = wait(20, || {
            let rules = content_rules::state();
            rules["loading"].is_null()
                && rules["error"]
                    .as_str()
                    .is_some_and(|error| error.starts_with("WebKit stopped while"))
        });
        let marker = dying.with_file_name(content_rules::compile_guard::MARKER_FILE);
        let after = content_rules::state();
        run.check(
            "helpers that keep dying keep the earlier rules and leave nothing for the next start",
            settled
                && gave_up
                && !marker.exists()
                && after["key"] == before["key"]
                && after["lists"] == before["lists"],
        );
        let _ = std::fs::remove_file(dying);
        content_rules::use_user_filters(Default::default());
        let _ = wait(10, || content_rules::state()["loading"].is_null());
    }

    fn processor_seconds(process: u32) -> Option<f64> {
        let told = std::process::Command::new("/bin/ps")
            .args(["-o", "cputime=", "-p", &process.to_string()])
            .output()
            .ok()?;
        let told = String::from_utf8(told.stdout).ok()?;
        told.trim().split(':').try_fold(0.0, |total, part| {
            Some(total * 60.0 + part.replace(',', ".").parse::<f64>().ok()?)
        })
    }

    fn a_helper_ends_with_ardia_in_the_middle_of_a_list(run: &mut Run, _base: &str) {
        use std::os::unix::process::CommandExt;
        let store = std::env::temp_dir()
            .join(format!("ardia-webkit-native-{}", std::process::id()))
            .join("orphan")
            .join("Store");
        let _ = std::fs::create_dir_all(&store);
        let rules: Vec<String> = (0..60_000)
            .map(|n| {
                format!(
                    r#"{{"action":{{"type":"block"}},"trigger":{{"url-filter":"host{n}[a-z]+/path{n}"}}}}"#
                )
            })
            .collect();
        let json = format!("[{}]", rules.join(","));
        let ended = std::env::current_exe()
            .and_then(|program| {
                std::process::Command::new(program)
                    .arg0("ardia-content-rules")
                    .arg(&store)
                    .stdin(std::process::Stdio::piped())
                    .stdout(std::process::Stdio::piped())
                    .spawn()
            })
            .and_then(|mut helper| {
                let missing = || std::io::Error::from(std::io::ErrorKind::BrokenPipe);
                let mut requests = helper.stdin.take().ok_or_else(missing)?;
                let mut answers = helper.stdout.take().ok_or_else(missing)?;
                let mut ready = [0; 2];
                answers.read_exact(&mut ready)?;
                for text in ["orphan", json.as_str()] {
                    requests.write_all(&(text.len() as u64).to_le_bytes())?;
                    requests.write_all(text.as_bytes())?;
                }
                let sent = processor_seconds(helper.id()).ok_or_else(missing)?;
                let compiling = wait(60, || {
                    processor_seconds(helper.id()).is_some_and(|now| now >= sent + 0.1)
                });
                drop(requests);
                let gone = wait(10, || {
                    helper.try_wait().is_ok_and(|status| status.is_some())
                });
                if !gone {
                    let _ = helper.kill();
                }
                let mut answered = Vec::new();
                answers.read_to_end(&mut answered)?;
                let left_in_order = helper.wait()?.success();
                Ok(ready == *b"R\x01" && compiling && gone && answered.is_empty() && left_in_order)
            });
        let left = std::fs::read_dir(&store).map_or(0, |files| {
            files
                .flatten()
                .filter(|file| file.file_name().to_string_lossy().contains("orphan"))
                .count()
        });
        run.check(
            "a helper ends with Ardia in the middle of a list and leaves no list behind",
            ended.is_ok_and(|ended| ended) && left == 0,
        );
    }

    fn quitting_while_the_helper_works_counts_as_no_crash(run: &mut Run, _base: &str) {
        let settled = wait(20, || {
            let rules = content_rules::state();
            rules["loading"].is_null() && rules["lists"].as_u64() >= Some(1)
        });
        let before = content_rules::state();
        let waiting = tell_helpers(HELPERS_WAIT, "");
        let marker = waiting.with_file_name(content_rules::compile_guard::MARKER_FILE);
        let filters = serde_json::json!({
            "digest": "nativequit",
            "network": [block("good-six")],
        });
        if let Ok(filters) = serde_json::from_value(filters) {
            content_rules::use_user_filters(filters);
        }
        let started = wait(10, || !content_rules::state()["loading"].is_null());
        let marked = wait(2, || marker.exists());
        let working = !content_rules::state()["loading"].is_null();
        let _ = std::fs::remove_file(waiting);
        let loaded = wait(20, || {
            let rules = content_rules::state();
            rules["loading"].is_null() && rules["key"] != before["key"]
        });
        run.check(
            "while the helper works nothing on disk counts as an unfinished compile",
            settled && started && working && !marked && loaded && !marker.exists(),
        );
        content_rules::use_user_filters(Default::default());
        let _ = wait(10, || content_rules::state()["loading"].is_null());
    }

    fn of_two_edits_in_a_row_the_later_one_counts(run: &mut Run, _base: &str) {
        let slow_to_read: String = (0..60_000)
            .map(|n| format!("||older-{n}.test^\n"))
            .chain(["||older-edit.test^\n".to_owned()])
            .collect();
        let blocked = |host: &str| {
            content_rules::strict_blocks(&format!("http://{host}/"), None, "native-test")
        };
        let folder = tell_helpers("unused", "");
        let saved = || {
            let file = folder.with_file_name("user-filters.json");
            std::fs::read_to_string(file).unwrap_or_default()
        };
        let ready = |text: &str| {
            let hosts: Vec<&str> = text.lines().collect();
            let digest = if hosts.is_empty() { "" } else { "nativelater" };
            let filters = serde_json::json!({ "digest": digest, "strictHosts": hosts });
            if let Ok(filters) = serde_json::from_value(filters) {
                content_rules::use_user_filters(filters);
            }
        };
        type Later<'a> = (&'a str, &'a dyn Fn(), bool);
        let later: [Later; 3] = [
            (
                "of two edits of somebody's own filters in a row the later one counts, on disk too",
                &|| content_rules::user_filters_text("||later-edit.test^".into()),
                true,
            ),
            (
                "filters that are ready to use count over an older edit that is still being read",
                &|| ready("later-edit.test"),
                true,
            ),
            ("so do filters that change nothing", &|| ready(""), false),
        ];
        for (name, make_later_edit, blocks) in later {
            content_rules::user_filters_text(slow_to_read.clone());
            make_later_edit();
            let later_won = wait(10, || blocked("later-edit.test") == blocks);
            let older_came_back = wait(5, || {
                blocked("older-edit.test") || saved().contains("older-edit.test")
            });
            run.check(
                name,
                later_won && !older_came_back && saved().contains("later-edit.test") == blocks,
            );
            content_rules::use_user_filters(Default::default());
            let _ = wait(10, || {
                content_rules::state()["loading"].is_null() && saved().is_empty()
            });
        }
        let _ = std::fs::remove_file(folder);
    }

    fn a_quit_waits_for_the_rule_files(run: &mut Run, _base: &str) {
        let filters = |digest: &str| {
            let parsed = serde_json::json!({ "digest": digest, "network": [block("good-seven")] });
            serde_json::from_value(parsed).unwrap_or_default()
        };
        let settled =
            || content_rules::unfinished_saves()(Instant::now() + Duration::from_secs(10));
        let _ = settled();
        let file = tell_helpers("user-filters.json", "");
        content_rules::use_user_filters(filters("nativesaved"));
        let saved = settled() == Settled::DONE
            && std::fs::read_to_string(&file).is_ok_and(|text| text.contains("nativesaved"));
        let _ = std::fs::remove_file(&file);
        let _ = std::fs::create_dir_all(file.join("in the way"));
        content_rules::use_user_filters(filters("nativerefused"));
        let refused = settled() == Settled::FAILED;
        content_rules::use_user_filters(filters("nativeagain"));
        let saves = content_rules::unfinished_saves();
        let _ = wait(1, || false);
        let _ = std::fs::remove_dir_all(&file);
        let saved_again = saves(Instant::now() + Duration::from_secs(10)) == Settled::DONE
            && std::fs::read_to_string(&file).is_ok_and(|text| text.contains("nativeagain"));
        run.check(
            "a quit waits for the rule files, tries a refused one again and says when it can't",
            saved && refused && saved_again,
        );
        content_rules::use_user_filters(Default::default());
        let _ = wait(10, || content_rules::state()["loading"].is_null());
    }

    fn click_at(tab: &TabId, window: &AnyObject, x: f64) {
        let Some(view) = page::view(tab) else {
            return;
        };
        let web = view.0.cast::<AnyObject>();
        for kind in [
            objc2_app_kit::NSEventType::LeftMouseDown,
            objc2_app_kit::NSEventType::LeftMouseUp,
        ] {
            unsafe {
                let number: isize = msg_send![window, windowNumber];
                let event: Retained<AnyObject> = msg_send![
                    class!(NSEvent),
                    mouseEventWithType: kind,
                    location: NSPoint::new(x, OFFSCREEN_SIZE.height - 100.0),
                    modifierFlags: objc2_app_kit::NSEventModifierFlags::empty(),
                    timestamp: 0.0f64,
                    windowNumber: number,
                    context: std::ptr::null::<AnyObject>(),
                    eventNumber: 0isize,
                    clickCount: 1isize,
                    pressure: 1.0f32
                ];
                if kind == objc2_app_kit::NSEventType::LeftMouseDown {
                    let _: () = msg_send![web, mouseDown: &*event];
                } else {
                    let _: () = msg_send![web, mouseUp: &*event];
                }
            }
        }
    }

    type VideoCase = (bool, &'static str, [Option<bool>; 3], &'static str);

    const WAITS: [Option<bool>; 3] = [Some(false), Some(true), Some(false)];

    fn a_blocked_site_plays_only_what_somebody_asks_for(run: &mut Run, base: &str) {
        let cases = [
            (
                false,
                "",
                [Some(true); 3],
                "on an allowed site a video opened inside the page, Play and the next one all play",
            ),
            (
                true,
                "",
                WAITS,
                "on a blocked site a video opened inside the page and the next one wait, and Play starts it",
            ),
            (
                true,
                "#closed",
                WAITS,
                "on a blocked site a video in a closed shadow root waits like one in the page",
            ),
            (
                true,
                "#hurried",
                WAITS,
                "on a blocked site a press the page used up before it reached a closed shadow root doesn't start a video",
            ),
        ];
        videos_play_as_expected(run, base, &cases);
    }

    fn a_blocked_site_plays_only_what_somebody_asks_for_in_a_frame(run: &mut Run, base: &str) {
        let cases = [
            (
                true,
                "#framed",
                WAITS,
                "on a blocked site a press in a shadow root that moved into a frame doesn't start a video on the page",
            ),
            (
                true,
                "#framedknown",
                [Some(true), None, None],
                "on a blocked site a press in a frame starts a video Ardia knew before it moved there",
            ),
            (
                true,
                "#framedplayer",
                [Some(true), None, None],
                "on a blocked site a press in a frame starts the video in the shadow root that moved there with it",
            ),
        ];
        videos_play_as_expected(run, base, &cases);
    }

    fn a_blocked_site_plays_only_what_somebody_asks_for_after_a_failed_source(
        run: &mut Run,
        base: &str,
    ) {
        let cases = [(
            true,
            "#sources",
            [None, Some(true), Some(true)],
            "on a blocked site a video somebody chose resumes after its first source failed",
        )];
        videos_play_as_expected(run, base, &cases);
    }

    fn videos_play_as_expected(run: &mut Run, base: &str, cases: &[VideoCase]) {
        let is = |tab: &TabId, code: &str| {
            evaluated_on(tab, &format!("post('result', String({code}))"))
                .is_some_and(|said| said.contains("true"))
        };
        let playing = "document.body.dataset.playing === 'true'";
        let settled = |tab: &TabId, done: &str| {
            let done = wait(12, || is(tab, done));
            let _ = wait(1, || false);
            done.then(|| is(tab, playing))
        };
        for &(blocked, kind, expected, check) in cases {
            site_settings::remember_policy(
                "native-test",
                base,
                &serde_json::json!({ "autoplay": { "value": if blocked { "block" } else { "allow" } } }),
            );
            let seen: Seen = Arc::new(Mutex::new(Vec::new()));
            let tab = TabId::new(format!("videos-{blocked}{kind}"));
            let opened = page::open(spec(&tab, format!("{base}/videos{kind}"), &seen)).is_some();
            let window = host_in_window(&tab);
            let loaded = opened
                && wait(10, || {
                    any(
                        &seen,
                        |e| matches!(e, WebKitEvent::Navigation(n) if !n.loading && n.title == "videos"),
                    )
                });
            let mut told = [None; 3];
            let mut leaked = true;
            if let Some(window) = &window {
                let resumes = kind == "#sources";
                if !resumes {
                    click_at(&tab, window, 100.0);
                    told[0] = settled(&tab, "document.body.dataset.opened === '1'");
                }
                click_at(&tab, window, 300.0);
                told[1] = settled(&tab, "document.body.dataset.pressed === '1'");
                let (then, done) = if resumes {
                    ("resume", "document.body.dataset.resumed === '1'")
                } else {
                    ("next", "document.body.dataset.opened === '2'")
                };
                let _ = evaluated_on(
                    &tab,
                    &format!("document.body.dataset.{then} = 1; post('result', '1')"),
                );
                told[2] = settled(&tab, done);
                leaked = is(&tab, "document.body.dataset.leaked === '1'");
                eprintln!(
                    "blocked {blocked} {kind}: link, Play, {then} {told:?}, closed root leaked {leaked}"
                );
                unsafe {
                    if let Some(view) = page::view(&tab) {
                        let _: () = msg_send![view.0.cast::<AnyObject>(), removeFromSuperview];
                    }
                    let _: () = msg_send![&**window, close];
                }
            }
            page::close(&tab);
            let as_expected = told
                .iter()
                .zip(expected)
                .all(|(told, expected)| expected.is_none() || *told == expected);
            run.check(check, loaded && as_expected && !leaked);
        }
        site_settings::remember_policy("native-test", base, &serde_json::json!({}));
    }

    fn a_dead_helper_costs_no_filter(run: &mut Run, _base: &str) {
        let filters = serde_json::json!({
            "digest": "nativetest",
            "network": [block("good-one"), block("(refused"), block("good-two")],
        });
        let settled = wait(20, || {
            let rules = content_rules::state();
            rules["loading"].is_null() && rules["lists"].as_u64() == Some(1)
        });
        let waiting_to_die = a_helper_dies_after(1);
        if let Ok(filters) = serde_json::from_value(filters) {
            content_rules::use_user_filters(filters);
        }
        let told = wait(20, || {
            let rules = content_rules::state();
            rules["loading"].is_null()
                && rules["error"]
                    .as_str()
                    .is_some_and(|error| error.starts_with("1 of your filters didn't compile"))
        });
        let rejected = || {
            waiting_to_die
                .parent()
                .and_then(|base| {
                    std::fs::read_to_string(base.join("user-filters-rejected.json")).ok()
                })
                .unwrap_or_default()
        };
        let only_the_bad_one =
            wait(5, || rejected().contains("(refused")) && !rejected().contains("good-");
        run.check(
            "a helper that dies in the search for a refused filter costs no other filter",
            settled && told && !waiting_to_die.exists() && only_the_bad_one,
        );
        content_rules::user_filters_text(String::new());
        let _ = wait(10, || {
            let rules = content_rules::state();
            rules["loading"].is_null() && rules["error"].is_null()
        });
    }

    fn rules(dir: &Path) -> PathBuf {
        let resources = dir.join("Resources");
        let folder = resources.join("ContentRules");
        let _ = std::fs::create_dir_all(&folder);
        let _ = std::fs::write(
            folder.join("rulesets.json"),
            r#"{"version":"native-test","digest":"nativetest","rulesets":[{"id":"native","enabled":true}]}"#,
        );
        let rule = r#"{"action":{"type":"block"},"trigger":{"url-filter":"blocked-by-rules"}}"#;
        let _ = std::fs::write(
            folder.join("native.rules"),
            deflate(&format!("b1\t{rule}\n")),
        );
        resources
    }

    fn spec(tab: &TabId, url: String, seen: &Seen) -> PageSpec {
        let sink = seen.clone();
        PageSpec {
            tab: tab.clone(),
            profile: "native-test".into(),
            private: false,
            url,
            zoom: 1.0,
            muted: false,
            inspectable: false,
            hidden_until_painted: true,
            backdrop: None,
            generation: page::next_generation(),
            history: page::OpeningHistory::Saved,
            sink: Arc::new(move |tab: TabId, event: WebKitEvent| {
                if let Ok(mut events) = sink.lock() {
                    events.push((tab, event));
                }
            }),
        }
    }

    fn cookie_of(tab: &TabId) -> Option<String> {
        let answer: Arc<Mutex<Option<Option<String>>>> = Arc::new(Mutex::new(None));
        let slot = answer.clone();
        page::evaluate(
            tab,
            "post(\"result\", JSON.stringify(document.cookie))",
            Box::new(move |value| {
                if let Ok(mut slot) = slot.lock() {
                    *slot = Some(value);
                }
            }),
        );
        wait(5, || answer.lock().is_ok_and(|a| a.is_some()))
            .then(|| answer.lock().ok().and_then(|a| a.clone()).flatten())
            .flatten()
    }

    fn held_offer(seen: &Seen) -> Option<String> {
        seen.lock().ok().and_then(|events| {
            events.iter().find_map(|(_, e)| match e {
                WebKitEvent::OpenPopup { held, .. } => Some(held.clone()),
                _ => None,
            })
        })
    }

    fn pick_rule(tab: &TabId, text: &str) -> Option<Value> {
        let script = format!(
            r#"const el = [...document.querySelectorAll("main *")].find((n) => n.childElementCount === 0 && n.textContent === {text});
const box = el.getBoundingClientRect();
const x = box.left + 4;
const y = box.top + box.height / 2;
const picker = window[Symbol.for("ardia.elementPicker")];
picker.start([x, y]).then((r) => {{
  const found = r && r.selector ? [...document.querySelectorAll(r.selector)] : [];
  const allShown = [...document.querySelectorAll("main *")].every((node) => getComputedStyle(node).display !== "none");
  if (r && r.selector) picker.unhide([r.selector]);
  post("result", JSON.stringify({{ selector: (r && r.selector) || null, refused: !!(r && r.refused), notUnique: !!(r && r.notUnique), matches: found.length, own: found.includes(el), allShown }}));
}});
document.dispatchEvent(new MouseEvent("click", {{ bubbles: true, cancelable: true, button: 0, clientX: x, clientY: y }}));"#,
            text = serde_json::to_string(text).ok()?,
        );
        evaluated_on(tab, &script).and_then(|json| serde_json::from_str(&json).ok())
    }

    fn picked_rules_find_only_the_picked_element(run: &mut Run, tab: &TabId) {
        let installed = evaluated_on(tab, &format!("{PICKER}\npost(\"result\", \"1\")"));
        if installed.as_deref() != Some("1") {
            run.check("the element picker installs in the page", false);
            return;
        }
        for text in ["plain id", "first card", "deep leaf", "deep anonymous"] {
            let picked = pick_rule(tab, text);
            let only = picked.as_ref().is_some_and(|p| {
                p["matches"] == 1 && p["own"] == true && p["selector"].is_string()
            });
            if !only {
                eprintln!("picked {text}: {picked:?}");
            }
            run.check(
                &format!("Hide Element's rule for \"{text}\" finds only the picked element"),
                only,
            );
        }
        let refused = pick_rule(tab, "too deep");
        let turned_down = refused.as_ref().is_some_and(|p| {
            p["refused"] == true
                && p["notUnique"] == true
                && p["selector"].is_null()
                && p["allShown"] == true
        });
        if !turned_down {
            eprintln!("picked too deep: {refused:?}");
        }
        run.check(
            "Hide Element turns down a pick no rule can single out, and hides nothing",
            turned_down,
        );
    }

    fn evaluated_on(tab: &TabId, script: &str) -> Option<String> {
        let answer: Arc<Mutex<Option<Option<String>>>> = Arc::new(Mutex::new(None));
        let slot = answer.clone();
        page::evaluate(
            tab,
            script,
            Box::new(move |value| {
                if let Ok(mut slot) = slot.lock() {
                    *slot = Some(value);
                }
            }),
        );
        wait(5, || answer.lock().is_ok_and(|a| a.is_some()));
        answer.lock().ok().and_then(|a| a.clone()).flatten()
    }

    type Asks = Arc<Mutex<Vec<file_panel::UploadAsk>>>;
    type Answers = Arc<Mutex<std::collections::VecDeque<ArmedPanel>>>;

    fn picked_names(tab: &TabId, field: &str) -> Option<String> {
        evaluated_on(
            tab,
            &format!("post(\"result\", JSON.stringify(document.body.dataset.{field} || \"\"))"),
        )
        .and_then(|json| serde_json::from_str::<String>(&json).ok())
    }

    fn click_field(tab: &TabId, field: &str) {
        let _ = evaluated_on(
            tab,
            &format!(
                "document.body.dataset.{field} = \"\"; document.getElementById(\"{field}\").click(); post(\"result\", \"1\")"
            ),
        );
    }

    const OFFSCREEN_SIZE: NSSize = NSSize::new(800.0, 600.0);

    fn host_in_window(tab: &TabId) -> Option<objc2::rc::Retained<AnyObject>> {
        let view = page::view(tab)?;
        unsafe {
            let view = &*view.0.cast::<NSView>();
            view.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), OFFSCREEN_SIZE));
            offscreen_window_showing(view)
        }
    }

    fn offscreen_window_showing(view: &NSView) -> Option<Retained<AnyObject>> {
        unsafe {
            let frame = NSRect::new(NSPoint::new(-20000.0, -20000.0), OFFSCREEN_SIZE);
            let window: *mut AnyObject = msg_send![class!(NSWindow), alloc];
            let window: *mut AnyObject = msg_send![
                window,
                initWithContentRect: frame,
                styleMask: 0usize,
                backing: 2usize,
                defer: objc2::runtime::Bool::YES
            ];
            let window = Retained::from_raw(window)?;
            let _: () = msg_send![&*window, setReleasedWhenClosed: objc2::runtime::Bool::NO];
            let content: *mut AnyObject = msg_send![&*window, contentView];
            let _: () = msg_send![content, addSubview: view];
            let _: () = msg_send![&*window, orderBack: std::ptr::null::<AnyObject>()];
            Some(window)
        }
    }

    fn site_zoom_follows_live_pages(run: &mut Run, base: &str) {
        let tabs = ["split-left", "split-right", "other-profile"].map(TabId::new);
        let events = [Seen::default(), Seen::default(), Seen::default()];
        let open = |index: usize| {
            let mut request = spec(&tabs[index], format!("{base}/strict"), &events[index]);
            request.profile = if index == 2 { "zoom-other" } else { "zoom" }.into();
            request.history = page::OpeningHistory::Fresh;
            page::open(request).is_some() && wait(10, titled(&events[index], "strict"))
        };
        let matches = |index: usize, wanted: f64| {
            page::web_of(&tabs[index])
                .is_some_and(|web| (unsafe { web.pageZoom() } - wanted).abs() < 1e-6)
                && events[index]
                    .lock()
                    .unwrap()
                    .iter()
                    .rev()
                    .find_map(|(tab, event)| match event {
                        WebKitEvent::Zoom(z) if tab == &tabs[index] => Some(*z),
                        _ => None,
                    })
                    .is_some_and(|z| (z - wanted).abs() < 1e-6)
        };
        let ready = (0..3).all(open);
        run.check("two live pages and an isolated profile load", ready);
        page::set_host_zoom("zoom", "other.example", 1.5);
        run.check(
            "a write for another host leaves every page alone",
            (0..3).all(|index| matches(index, 1.0)),
        );
        page::set_host_zoom("zoom", "127.0.0.1", 1.25);
        run.check(
            "zoom carried from another engine reaches live pages",
            matches(0, 1.25) && matches(1, 1.25) && matches(2, 1.0),
        );
        let mut consistent = ready;
        for first in 0..2 {
            for second in 0..2 {
                for start in [1.0, 1.25, 1.5] {
                    for end in [1.0, 1.25, 1.5] {
                        for (index, zoom) in [(first, start), (second, end)] {
                            page::set_zoom(&tabs[index], zoom);
                            consistent &= matches(0, zoom) && matches(1, zoom) && matches(2, 1.0);
                        }
                    }
                }
            }
        }
        run.check(
            "every pair of site zoom writes updates both views and their tabs only",
            consistent,
        );
        page::set_zoom(&tabs[0], 1.5);
        page::close(&tabs[1]);
        events[1].lock().unwrap().clear();
        run.check(
            "a duplicate inherits the last site zoom",
            open(1) && matches(1, 1.5),
        );
        page::zoom_step(&tabs[1], 0);
        run.check(
            "reset reaches the original page",
            matches(0, 1.0) && matches(1, 1.0),
        );
        for tab in &tabs {
            page::close(tab);
        }
    }

    fn site_zoom_and_prompt_cancellation(run: &mut Run, base: &str) {
        use app::webkit::permissions::{self, Settled};
        use std::cell::RefCell;
        use std::rc::Rc;

        let peer = TabId::new("prompt-peer");
        let peer_events = Seen::default();
        page::open(spec(&peer, format!("{base}/strict"), &peer_events));
        run.check(
            "the peer page loads",
            wait(10, titled(&peer_events, "strict")),
        );
        let answers = Rc::new(RefCell::new(Vec::new()));
        let ask = |tab: &TabId| {
            let replies = answers.clone();
            let owner = tab.clone();
            permissions::settle(
                tab,
                "native-test",
                base,
                vec!["camera".into()],
                Box::new(move |ok| replies.borrow_mut().push((owner, ok))),
                &[None],
            )
        };
        let Settled::Asked(other) = ask(&peer) else {
            panic!("the other tab needs its own permission request");
        };
        for dialog in ["alert", "confirm", "prompt"] {
            for action in ["reload", "navigate", "close"] {
                let tab = TabId::new(format!("{dialog}-{action}"));
                let events = Seen::default();
                page::open(spec(&tab, format!("{base}/strict"), &events));
                let window = host_in_window(&tab).expect("offscreen dialog host");
                let ready = wait(10, titled(&events, "strict"));
                let Settled::Asked(id) = ask(&tab) else {
                    panic!("the live page needs its own permission request");
                };
                let showing = || shown_dialog_view(&tab, page::DIALOG_FIRST_BUTTON).is_some();
                let shown = ready
                    && page::run_bookmarklet(&tab, &format!("{dialog}('question')"))
                    && wait(10, showing);
                let joined = matches!(ask(&tab), Settled::Joined);
                page::set_zoom(&peer, 1.25);
                let zoomed = page::web_of(&tab)
                    .is_some_and(|web| (unsafe { web.pageZoom() } - 1.25).abs() < 1e-6);
                let document = page::document_count(&tab);
                match action {
                    "reload" => page::reload(&tab, false),
                    "navigate" => page::load(&tab, &format!("{base}/theme")),
                    _ => page::close(&tab),
                }
                let settled = if action == "close" {
                    !page::has(&tab)
                } else {
                    wait(10, || page::document_count(&tab) > document)
                        && evaluated_on(&tab, "post('result', 'alive')").as_deref() == Some("alive")
                };
                run.check(
                    &format!(
                        "{action} releases {dialog} and both permission waiters on its page only"
                    ),
                    shown
                        && joined
                        && zoomed
                        && settled
                        && !showing()
                        && permissions::resolve(&id, true).is_none()
                        && *answers.borrow() == [(tab.clone(), false), (tab.clone(), false)]
                        && shown_dialog_view(&peer, page::DIALOG_FIRST_BUTTON).is_none(),
                );
                answers.borrow_mut().clear();
                page::set_zoom(&peer, 1.0);
                page::close(&tab);
                unsafe {
                    let _: () = msg_send![&*window, close];
                }
            }
        }
        run.check(
            "the other page can still answer its request",
            permissions::resolve(&other, true).is_some()
                && *answers.borrow() == [(peer.clone(), true)],
        );
        page::close(&peer);
    }

    fn webkit_switch_frame_follows_native_visibility(run: &mut Run, base: &str) {
        use app::coordinator::{AppCoordinator, CoordinatorConfig};
        use state::{BrowserState, BrowserStore, ids::IdGen, persistence::session::SessionData};
        use ui::UiHost;

        let _scope = app::control_scope::ControlScope::isolated();
        let store = Arc::new(BrowserStore::in_memory(
            BrowserState::from_session(SessionData::fresh(Default::default()), 0),
            IdGen::with_launch("webkit-switch-frame"),
        ));
        let app = AppCoordinator::new(
            store,
            Arc::new(engine::MockBrowserEngine::started()),
            CoordinatorConfig {
                scratch: true,
                ..Default::default()
            },
        );
        let seen = Arc::new(Mutex::new(Vec::new()));
        let tab = TabId::new("webkit-switch-frame");
        page::open(spec(&tab, format!("{base}/theme"), &seen));
        let frame = || app.page_frame(&tab);
        let detached = frame();
        run.check(
            "the switch host reports a detached WebKit page as hidden",
            detached.is_some_and(|frame| frame.widget_hidden),
        );
        let presents_after = |before: Option<engine::PageFrame>| {
            wait(5, || {
                before.zip(frame()).is_some_and(|(before, current)| {
                    !current.widget_hidden && before.mark != current.mark
                })
            })
        };
        let Some((web, window, container)) = host_in_hidden_container(&tab) else {
            page::close(&tab);
            run.check(
                "the WebKit switch test page mounts in a hidden native container",
                false,
            );
            return;
        };
        unsafe {
            let _: () = msg_send![&*web, _setWindowOcclusionDetectionEnabled: false];
        }
        let mounted = frame();
        run.check(
            "the switch host reports a WebKit page mounted in a hidden container as hidden",
            mounted.is_some_and(|frame| frame.widget_hidden),
        );
        container.setHidden(false);
        run.check(
            "the switch host reports a WebKit page whose container is shown as visible",
            frame().is_some_and(|frame| !frame.widget_hidden),
        );
        run.check(
            "a WebKit page's first presentation after mounting advances the switch host's mark",
            presents_after(mounted),
        );
        let drawn = frame();
        container.setHidden(true);
        let hidden = frame();
        run.check(
            "hiding the container keeps the drawn mark and reports the WebKit page as hidden",
            drawn
                .zip(hidden)
                .is_some_and(|(drawn, hidden)| hidden.widget_hidden && hidden.mark == drawn.mark),
        );
        container.setHidden(false);
        run.check(
            "a WebKit page shown again advances the mark only after it presents again",
            presents_after(hidden),
        );
        let before_move = frame();
        web.removeFromSuperview();
        let moved = host_in_window(&tab);
        run.check(
            "a WebKit page moved straight into a shown window advances the mark once it presents there",
            moved.is_some() && presents_after(before_move),
        );
        container.setHidden(true);
        container.addSubview(&web);
        container.setHidden(false);
        page::close(&tab);
        web.removeFromSuperview();
        unsafe {
            let _: () = msg_send![&*window, close];
            if let Some(moved) = moved {
                let _: () = msg_send![&*moved, close];
            }
        }
        pump(Duration::from_millis(500));
        run.check(
            "a WebKit page closed just after unhiding outlives its late presentation with no switch frame",
            frame().is_none(),
        );
    }

    fn host_in_hidden_container(
        tab: &TabId,
    ) -> Option<(Retained<WKWebView>, Retained<AnyObject>, Retained<NSView>)> {
        let web = page::web_of(tab)?;
        let bounds = NSRect::new(NSPoint::new(0.0, 0.0), OFFSCREEN_SIZE);
        let container: Retained<NSView> = unsafe {
            let container: objc2::rc::Allocated<NSView> =
                msg_send![fake_native_view_container_class(), alloc];
            msg_send![container, initWithFrame: bounds]
        };
        container.setHidden(true);
        web.setFrame(bounds);
        container.addSubview(&web);
        let window = offscreen_window_showing(&container)?;
        Some((web, window, container))
    }

    fn webkit_feature(preferences: &AnyObject, name: &str) -> Option<bool> {
        unsafe {
            let class = preferences.class();
            let listed: bool = msg_send![class, respondsToSelector: sel!(_features)];
            let readable: bool =
                msg_send![preferences, respondsToSelector: sel!(_isEnabledForFeature:)];
            let settable: bool =
                msg_send![preferences, respondsToSelector: sel!(_setEnabled:forFeature:)];
            if !listed || !readable || !settable {
                return None;
            }
            let features: Retained<NSArray<AnyObject>> = msg_send![class, _features];
            let feature = features.iter().find(|feature| {
                let key: Retained<NSString> = msg_send![&**feature, key];
                key.to_string() == name
            })?;
            Some(msg_send![preferences, _isEnabledForFeature: &*feature])
        }
    }

    fn pages_and_popups_turn_on_webkits_own_protected_video_decoding(run: &mut Run, base: &str) {
        const DECODING: &str = "VideoRendererUseDecompressionSessionForProtected";
        let untouched =
            unsafe { WKPreferences::new(MainThreadMarker::new().expect("main thread")) };
        run.check(
            "a missing WebKit setting reads as unavailable, not as off",
            webkit_feature(&NSObject::new(), DECODING).is_none()
                && webkit_feature(&untouched, "ArdiaNoSuchFeature").is_none(),
        );

        app::webkit::site_answers::note("native-test", base, "popups", Some(true));
        let seen = Seen::default();
        let [page_tab, popup_tab] = ["protected-page", "protected-popup"].map(TabId::new);
        let opened = page::open(spec(&page_tab, format!("{base}/popper"), &seen)).is_some();
        let adopted = wait(10, || held_offer(&seen).is_some())
            && held_offer(&seen).is_some_and(|held| {
                page::adopt_held(&held, spec(&popup_tab, format!("{base}/popup"), &seen)).is_some()
            });
        run.check("the page opens and its popup gets a tab", opened && adopted);
        if webkit_feature(&untouched, DECODING).is_some() {
            let on = |tab: &TabId| {
                page::web_of(tab).is_some_and(|web| {
                    let preferences = unsafe { web.configuration().preferences() };
                    webkit_feature(&preferences, DECODING) == Some(true)
                })
            };
            run.check(
                "a page has WebKit's own protected video decoding on",
                on(&page_tab),
            );
            run.check(
                "a popup has WebKit's own protected video decoding on",
                on(&popup_tab),
            );
        } else {
            eprintln!("skip WebKit's own protected video decoding (this WebKit doesn't have it)");
        }
        page::close(&popup_tab);
        page::close(&page_tab);
        app::webkit::site_answers::note("native-test", base, "popups", None);
    }

    fn worker_opener_follows_native_visibility(run: &mut Run, base: &str) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let [a, b] = ["worker-a", "worker-b"].map(|id| {
            let tab = TabId::new(id);
            page::open(spec(&tab, format!("{base}/strict"), &seen));
            let (web, window, container) =
                host_in_hidden_container(&tab).expect("mount worker opener");
            (tab, web, window, container)
        });
        run.check(
            "both worker openers commit the same origin",
            wait(10, || {
                [&a.0, &b.0].into_iter().all(|tab| {
                    page::committed_document(tab).is_some_and(|(_, origin)| origin == base)
                })
            }),
        );
        let opener = || page::live_tab_for("native-test", Some(base)).map(|(tab, _)| tab);
        for ((shown, _, _, front), (_, web, _, back)) in [(&a, &b), (&b, &a)] {
            front.setHidden(false);
            back.setHidden(true);
            run.check(
                "a worker prefers the shown tab over a tab hidden by its container",
                web.window().is_some()
                    && !web.isHidden()
                    && web.isHiddenOrHasHiddenAncestor()
                    && opener().as_ref() == Some(shown),
            );
            web.removeFromSuperview();
            run.check(
                "a worker prefers the shown tab over a detached tab",
                web.window().is_none()
                    && !web.isHiddenOrHasHiddenAncestor()
                    && opener().as_ref() == Some(shown),
            );
            back.addSubview(web);
        }
        for (tab, web, window, _) in [a, b] {
            page::close(&tab);
            web.removeFromSuperview();
            unsafe {
                let _: () = msg_send![&*window, close];
            }
        }
    }

    struct PromptField {
        value: String,
        width: f64,
        editable: bool,
        single_line: bool,
        scrollable: bool,
        wraps: bool,
    }

    fn shown_dialog_view(tab: &TabId, tag: isize) -> Option<Retained<AnyObject>> {
        let web: *mut AnyObject = page::view(tab)?.0.cast();
        unsafe { msg_send![web, viewWithTag: tag] }
    }

    fn press_dialog_button(tab: &TabId, tag: isize) -> bool {
        shown_dialog_view(tab, tag).is_some_and(|button| unsafe {
            let _: () = msg_send![&*button, performClick: std::ptr::null::<AnyObject>()];
            true
        })
    }

    fn shown_prompt_field(tab: &TabId) -> Option<PromptField> {
        let field = shown_dialog_view(tab, page::DIALOG_FIELD_TAG)?;
        unsafe {
            let is_text_field: bool = msg_send![&*field, isKindOfClass: class!(NSTextField)];
            if !is_text_field {
                return None;
            }
            let value: Retained<NSString> = msg_send![&*field, stringValue];
            let frame: NSRect = msg_send![&*field, frame];
            let cell: Retained<AnyObject> = msg_send![&*field, cell];
            Some(PromptField {
                value: value.to_string(),
                width: frame.size.width,
                editable: msg_send![&*field, isEditable],
                single_line: msg_send![&*field, usesSingleLineMode],
                scrollable: msg_send![&*cell, isScrollable],
                wraps: msg_send![&*cell, wraps],
            })
        }
    }

    fn long_prompts_stay_on_one_scrolling_line(
        run: &mut Run,
        tab: &TabId,
        base: &str,
        seen: &Seen,
    ) {
        let Some(window) = host_in_window(tab) else {
            run.check("the page hosts in a window for the prompt check", false);
            return;
        };
        let expected = format!("https://example.com/{}end", "reading-list/".repeat(12));
        page::load(tab, &format!("{base}/long-prompt"));
        let mut field = None;
        wait(10, || {
            field = shown_prompt_field(tab);
            field.is_some()
        });
        run.check(
            "a page prompt shows its field while ARDIA_BACKGROUND is unset",
            std::env::var_os("ARDIA_BACKGROUND").is_none() && field.is_some(),
        );
        if let Some(field) = &field {
            eprintln!(
                "prompt field: width={} editable={} singleLine={} scrollable={} wraps={} chars={}",
                field.width,
                field.editable,
                field.single_line,
                field.scrollable,
                field.wraps,
                field.value.chars().count()
            );
            run.check(
                "a long prompt value stays on one horizontally scrolling line",
                field.value == expected
                    && field.editable
                    && field.single_line
                    && field.scrollable
                    && !field.wraps
                    && field.width == 340.0,
            );
        }
        let first = shown_dialog_view(tab, page::DIALOG_FIELD_TAG);
        let accepted = press_dialog_button(tab, page::DIALOG_FIRST_BUTTON);
        let next_shown = wait(10, || {
            shown_dialog_view(tab, page::DIALOG_FIELD_TAG).is_some_and(|next| {
                first
                    .as_ref()
                    .is_some_and(|first| !std::ptr::eq(&*next, &**first))
            })
        });
        let cancelled = next_shown && press_dialog_button(tab, page::DIALOG_FIRST_BUTTON + 1);
        run.check(
            "OK hands the page the long value unchanged and Cancel hands it null",
            field.is_some()
                && accepted
                && cancelled
                && wait(10, titled(seen, "prompt-kept-then-cancelled")),
        );
        unsafe {
            let web: *mut AnyObject = page::view(tab).map_or(std::ptr::null_mut(), |v| v.0.cast());
            if !web.is_null() {
                let _: () = msg_send![web, removeFromSuperview];
            }
            let _: () = msg_send![&*window, close];
        }
    }

    fn event_count(seen: &Seen) -> usize {
        seen.lock().map_or(0, |events| events.len())
    }

    fn events_between(seen: &Seen, from: usize, to: usize) -> String {
        let listed: Vec<String> = seen
            .lock()
            .map(|events| {
                events
                    .iter()
                    .take(to)
                    .skip(from)
                    .map(|(_, event)| format!("{event:?}").chars().take(240).collect())
                    .collect()
            })
            .unwrap_or_default();
        if listed.is_empty() {
            "none".to_owned()
        } else {
            listed.join("\n    ")
        }
    }

    fn load_state(tab: &TabId) -> String {
        let Some(view) = page::view(tab) else {
            return "no page".to_owned();
        };
        unsafe {
            let web: *mut AnyObject = view.0.cast();
            let url: Option<Retained<AnyObject>> = msg_send![web, URL];
            let url: Option<Retained<NSString>> =
                url.and_then(|url| msg_send![&*url, absoluteString]);
            let progress: f64 = msg_send![web, estimatedProgress];
            let loading: bool = msg_send![web, isLoading];
            format!(
                "loading={loading} progress={progress:.2} url={}",
                url.map_or_else(|| "none".to_owned(), |url| url.to_string())
            )
        }
    }

    struct BeforeStop {
        load_event: usize,
        stop_event: usize,
        requests: usize,
    }

    fn pending_requests(server: &Server) -> usize {
        server
            .pending_requests
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    fn loading_ends_after_stop(
        tab: &TabId,
        seen: &Seen,
        server: &Server,
        before: &BeforeStop,
    ) -> bool {
        let ended = || !services::page_loading(tab);
        let stopped = Instant::now();
        if wait(5, ended) {
            return true;
        }
        let waited = stopped.elapsed();
        let state = load_state(tab);
        let events = events_between(seen, before.stop_event, usize::MAX);
        let outcome = if wait(30, ended) {
            format!("loading ended late, after {:?}", stopped.elapsed())
        } else {
            format!("loading never ended in {:?}", stopped.elapsed())
        };
        eprintln!(
            "still loading {waited:?} after Stop: {state}\n  {outcome}: {}\n  /pending requests: {} at Stop, {} since\n  events from the load to Stop:\n    {}\n  events in the first {waited:?} after Stop:\n    {events}",
            load_state(tab),
            before.requests,
            pending_requests(server).saturating_sub(before.requests),
            events_between(seen, before.load_event, before.stop_event),
        );
        false
    }

    fn uploads_reach_the_page(
        run: &mut Run,
        tab: &TabId,
        dir: &Path,
        base: &str,
        seen: &Seen,
        server: &Server,
    ) {
        let asks: Asks = Arc::new(Mutex::new(Vec::new()));
        let answers: Answers = Arc::new(Mutex::new(std::collections::VecDeque::new()));
        let (seen_asks, queued) = (asks.clone(), answers.clone());
        file_panel::install(Arc::new(move |_tab, ask| {
            if let Ok(mut seen) = seen_asks.lock() {
                seen.push(ask.clone());
            }
            queued
                .lock()
                .ok()
                .and_then(|mut q| q.pop_front())
                .unwrap_or(ArmedPanel::Cancel)
        }));
        let files: Vec<String> = ["a.txt", "b.txt"]
            .iter()
            .map(|name| {
                let path = dir.join(name);
                let _ = std::fs::write(&path, name.as_bytes());
                path.to_string_lossy().into_owned()
            })
            .collect();
        let answer = |panel: ArmedPanel| {
            if let Ok(mut q) = answers.lock() {
                q.push_back(panel);
            }
        };
        let asked = || asks.lock().map(|a| a.clone()).unwrap_or_default();

        click_field(tab, "many");
        pump(Duration::from_millis(500));
        run.check(
            "a file field on a page outside any window is never offered a panel",
            asked().is_empty() && picked_names(tab, "many").as_deref() == Some(""),
        );

        let Some(window) = host_in_window(tab) else {
            run.check("the page hosts in a window for the upload checks", false);
            return;
        };
        answer(ArmedPanel::Chose(files.clone()));
        click_field(tab, "many");
        run.check(
            "a multiple file field receives every chosen file through the WebKit panel",
            wait(5, || {
                picked_names(tab, "many").as_deref() == Some("a.txt,b.txt")
            }) && asked().last().is_some_and(|a| a.multiple && !a.directories),
        );
        answer(ArmedPanel::Chose(files.clone()));
        click_field(tab, "one");
        run.check(
            "a single file field receives only the first chosen file",
            wait(5, || picked_names(tab, "one").as_deref() == Some("a.txt"))
                && asked().last().is_some_and(|a| !a.multiple),
        );
        answer(ArmedPanel::Cancel);
        click_field(tab, "one");
        let cancelled_quietly =
            wait(5, || asked().len() == 3) && picked_names(tab, "one").as_deref() == Some("");
        answer(ArmedPanel::Chose(vec![files[1].clone()]));
        click_field(tab, "one");
        run.check(
            "a cancelled panel leaves the field empty and the next pick still lands",
            cancelled_quietly
                && wait(5, || picked_names(tab, "one").as_deref() == Some("b.txt"))
                && asked().len() == 4,
        );
        answer(ArmedPanel::NotArmed);
        click_field(tab, "one");
        let sheet_up = wait(5, || {
            let sheet: Option<objc2::rc::Retained<AnyObject>> =
                unsafe { msg_send![&*window, attachedSheet] };
            sheet.is_some_and(|sheet| unsafe {
                let open: objc2::runtime::Bool =
                    msg_send![&*sheet, isKindOfClass: class!(NSOpenPanel)];
                open.as_bool()
            })
        });
        let before = seen.lock().map(|events| events.len()).unwrap_or(0);
        page::load(tab, &format!("{base}/upload?again"));
        let sheet_gone = wait(5, || {
            let sheet: Option<objc2::rc::Retained<AnyObject>> =
                unsafe { msg_send![&*window, attachedSheet] };
            sheet.is_none()
        });
        run.check(
            "an unarmed chooser shows the open panel as a sheet, and leaving the page takes it away",
            sheet_up
                && sheet_gone
                && wait(10, || {
                    seen.lock().is_ok_and(|events| {
                        events.iter().skip(before).any(|(_, e)| {
                            matches!(e, WebKitEvent::Navigation(n) if n.url.ends_with("/upload?again") && !n.loading)
                        })
                    })
                }),
        );
        let committed = page::committed_document(tab);
        let expected_origin = site_settings::origin_of(base);
        let load_event = event_count(seen);
        page::load(tab, &format!("http://localhost:{}/pending", server.port));
        let pending = wait(10, || {
            server.pending.lock().is_ok_and(|request| request.is_some())
        });
        run.check("the cross-origin request reaches the server", pending);
        let during_pending = page::committed_document(tab);
        run.check(
            "a pending navigation keeps the committed document count and origin paired",
            pending
                && committed.as_ref().is_some_and(|(count, origin)| {
                    *count > 0 && Some(origin.as_str()) == expected_origin.as_deref()
                })
                && during_pending == committed,
        );
        let before_stop = BeforeStop {
            load_event,
            stop_event: event_count(seen),
            requests: pending_requests(server),
        };
        page::stop(tab);
        drop(server.pending.lock().expect("pending request").take());
        run.check(
            "the pending navigation stops",
            loading_ends_after_stop(tab, seen, server, &before_stop),
        );
        unsafe {
            let view: *mut AnyObject = page::view(tab).map_or(std::ptr::null_mut(), |v| v.0.cast());
            if !view.is_null() {
                let _: () = msg_send![view, removeFromSuperview];
            }
            let _: () = msg_send![&*window, close];
        }
    }

    fn one_run_loop_turn(_: Duration) {
        unsafe {
            let run_loop: *mut AnyObject = msg_send![class!(NSRunLoop), currentRunLoop];
            let past: *mut AnyObject = msg_send![class!(NSDate), distantPast];
            let mode = NSString::from_str("kCFRunLoopDefaultMode");
            let _: bool = msg_send![run_loop, runMode: &*mode, beforeDate: past];
        }
        std::thread::sleep(Duration::from_millis(1));
    }

    fn a_redirect_is_changing_process(tab: &TabId, base: &str, server: &Server) -> bool {
        (0..5).any(|round| {
            page::load(tab, &format!("{base}/to-other-site"));
            let changing =
                crate::common::wait_until(Duration::from_secs(3), one_run_loop_turn, || {
                    services::page_loading(tab)
                        && page::web_of(tab)
                            .is_some_and(|web| unsafe { web.estimatedProgress() } >= 1.0)
                });
            if !changing {
                eprintln!("redirect round {round} missed the change of process");
                page::stop(tab);
                drop(server.pending.lock().expect("pending request").take());
                wait(5, || !services::page_loading(tab));
            }
            changing
        })
    }

    fn a_stop_while_a_redirect_changes_process_ends_the_load(
        run: &mut Run,
        tab: &TabId,
        base: &str,
        seen: &Seen,
        server: &Server,
    ) {
        let home = services::page_url(tab).unwrap_or_default();
        let changing = a_redirect_is_changing_process(tab, base, server);
        run.check(
            "a redirect to another site leaves its old process before the new one reports a start",
            changing,
        );
        let before = seen.lock().map_or(0, |events| events.len());
        page::stop(tab);
        run.check(
            "Stop ends a load whose redirect is changing process",
            wait(5, || !services::page_loading(tab)),
        );
        run.check(
            "a stopped redirect puts back the address of the page still showing",
            wait(5, || {
                seen.lock().is_ok_and(|events| {
                    events.iter().skip(before).any(|(_, e)| {
                        matches!(e, WebKitEvent::Navigation(n) if !n.loading && n.url == home && n.committed_url == home)
                    })
                })
            }) && services::page_url(tab).as_deref() == Some(home.as_str()),
        );
        drop(server.pending.lock().expect("pending request").take());
        let documents = page::document_count(tab);
        page::load(tab, &format!("{base}/theme"));
        run.check(
            "the next load after a stopped redirect finishes",
            wait(10, || {
                page::document_count(tab) > documents && !services::page_loading(tab)
            }),
        );
    }

    fn an_early_stop_ends_only_the_load_it_was_pressed_for(
        run: &mut Run,
        base: &str,
        server: &Server,
    ) {
        let seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let tab = TabId::new("native-early-stop");
        let opened = page::open(spec(&tab, format!("{base}/strict"), &seen)).is_some();
        let window = host_in_window(&tab);
        let settled_on = |path: &str| {
            !services::page_loading(&tab)
                && page::web_of(&tab).is_some_and(|web| page::current_url(&web).ends_with(path))
        };
        let ready = opened && window.is_some() && wait(20, || settled_on("/strict"));
        let cross_site = format!("http://localhost:{}/pending", server.port);
        let forget_request = || drop(server.pending.lock().expect("pending request").take());
        for (load, url, presses) in [
            ("a load from another site", cross_site.clone(), 1),
            (
                "a load from another site, pressed twice",
                cross_site.clone(),
                2,
            ),
            ("a load from the same site", format!("{base}/pending"), 1),
            ("a redirected load", format!("{base}/to-pending"), 1),
        ] {
            page::load(&tab, &url);
            for _ in 0..presses {
                page::stop(&tab);
            }
            let ended = wait(5, || settled_on("/strict"));
            if !ended {
                eprintln!("after an early Stop: {}", load_state(&tab));
            }
            run.check(
                &format!("Stop before the start ends {load}"),
                ready && ended,
            );
            forget_request();
        }
        let commits_after_early_stop = |path: &str, next: &dyn Fn()| {
            page::load(&tab, &cross_site);
            page::stop(&tab);
            let before = page::document_count(&tab);
            next();
            let committed = wait(10, || {
                page::document_count(&tab) > before && settled_on(path)
            });
            if !committed {
                eprintln!("after an early Stop and a new load: {}", load_state(&tab));
            }
            forget_request();
            ready && committed
        };
        run.check(
            "an address opened right after an early Stop loads",
            commits_after_early_stop("/theme", &|| page::load(&tab, &format!("{base}/theme"))),
        );
        run.check(
            "Reload right after an early Stop reloads",
            commits_after_early_stop("/theme", &|| page::reload(&tab, false)),
        );
        run.check(
            "Back right after an early Stop goes back",
            commits_after_early_stop("/strict", &|| page::go_back(&tab)),
        );
        a_refused_load_leaves_the_tab_as_it_was(run, base, server, &tab, &seen);
        a_refused_load_leaves_no_older_load_running(run, base, server, &tab);
        page::close(&tab);

        let fresh = TabId::new("native-early-stop-new");
        let before_fresh = event_count(&seen);
        let opened = page::open(spec(&fresh, cross_site.clone(), &seen)).is_some();
        let loading = services::page_loading(&fresh);
        page::stop(&fresh);
        run.check(
            "a new tab stopped before its first page reports no address to replace its own",
            wait(5, || {
                last_navigation(&seen, before_fresh)
                    .is_some_and(|told| !told.loading && told.url.is_empty())
            }),
        );
        page::go_back(&fresh);
        run.check(
            "Back with no page to go to leaves the early Stop to the new tab's first load",
            opened && loading && wait(5, || !services::page_loading(&fresh)),
        );
        page::close(&fresh);
        forget_request();
        if let Some(window) = window {
            let _: () = unsafe { msg_send![&*window, close] };
        }
    }

    fn last_navigation(seen: &Seen, from: usize) -> Option<WebKitNavigation> {
        seen.lock().ok().and_then(|events| {
            events
                .iter()
                .skip(from)
                .rev()
                .find_map(|(_, event)| match event {
                    WebKitEvent::Navigation(told) => Some(told.clone()),
                    _ => None,
                })
        })
    }

    fn history_address(web: &WKWebView) -> String {
        unsafe {
            let list: Retained<AnyObject> = msg_send![web, backForwardList];
            let item: Option<Retained<AnyObject>> = msg_send![&*list, currentItem];
            let url: Option<Retained<AnyObject>> = item.and_then(|item| msg_send![&*item, URL]);
            let text: Option<Retained<NSString>> =
                url.and_then(|url| msg_send![&*url, absoluteString]);
            text.map_or_else(String::new, |text| text.to_string())
        }
    }

    fn history_entry(web: &WKWebView, place: isize) -> Option<Retained<AnyObject>> {
        unsafe {
            let list: Retained<AnyObject> = msg_send![web, backForwardList];
            msg_send![&*list, itemAtIndex: place]
        }
    }

    static LOSES_KEPT_PAGES: std::sync::atomic::AtomicBool =
        std::sync::atomic::AtomicBool::new(false);
    static OWN_DECISION: std::sync::OnceLock<objc2::runtime::Imp> = std::sync::OnceLock::new();

    unsafe extern "C-unwind" fn decide_after_losing_kept_pages(
        page: *mut AnyObject,
        name: objc2::runtime::Sel,
        web: *mut AnyObject,
        action: *mut AnyObject,
        preferences: *mut AnyObject,
        handler: *mut AnyObject,
    ) {
        type Decide = unsafe extern "C-unwind" fn(
            *mut AnyObject,
            objc2::runtime::Sel,
            *mut AnyObject,
            *mut AnyObject,
            *mut AnyObject,
            *mut AnyObject,
        );
        let own = OWN_DECISION.get().expect("the page's own decision");
        let own: Decide = unsafe { std::mem::transmute(*own) };
        if !LOSES_KEPT_PAGES.swap(false, std::sync::atomic::Ordering::AcqRel) {
            return unsafe { own(page, name, web, action, preferences, handler) };
        }
        let handler: Retained<AnyObject> = unsafe { msg_send![handler, copy] };
        let kept = [page, web, action, preferences]
            .map(|one| unsafe { Retained::retain(one) }.expect("an argument of the decision"));
        let decide: block2::RcBlock<dyn Fn()> = block2::RcBlock::new(move || {
            let [page, web, action, preferences] =
                kept.each_ref().map(|one| Retained::as_ptr(one).cast_mut());
            let handler = Retained::as_ptr(&handler).cast_mut();
            unsafe { own(page, name, web, action, preferences, handler) };
        });
        unsafe {
            let setup: Retained<AnyObject> = msg_send![web, configuration];
            let store: Retained<AnyObject> = msg_send![&*setup, websiteDataStore];
            let all: Retained<AnyObject> =
                msg_send![class!(WKWebsiteDataStore), allWebsiteDataTypes];
            let ever: Retained<AnyObject> = msg_send![class!(NSDate), distantPast];
            let _: () = msg_send![
                &*store,
                removeDataOfTypes: &*all,
                modifiedSince: &*ever,
                completionHandler: &*decide
            ];
        }
    }

    fn lose_kept_pages_at_the_next_decision() {
        OWN_DECISION.get_or_init(|| {
            let class = AnyClass::get(c"ArdiaGpuiWebKitPage").expect("the page class");
            let decide =
                objc2::sel!(webView:decidePolicyForNavigationAction:preferences:decisionHandler:);
            let method = class.instance_method(decide).expect("the decision");
            let own = method.implementation();
            let ours: objc2::runtime::Imp =
                unsafe { std::mem::transmute(decide_after_losing_kept_pages as *const ()) };
            unsafe { method.set_implementation(ours) };
            own
        });
        LOSES_KEPT_PAGES.store(true, std::sync::atomic::Ordering::Release);
    }

    fn a_history_step_shows_its_page_after_webkit_lost_the_copy_it_kept(run: &mut Run, base: &str) {
        type StepBy = fn(&TabId, &WKWebView);
        let seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let tab = TabId::new("native-lost-step");
        let (first, second) = ("/strict", "/theme");
        let opened = page::open(spec(&tab, format!("{base}{first}"), &seen)).is_some();
        let window = host_in_window(&tab);
        let settled_on = |path: &str| {
            !services::page_loading(&tab)
                && page::web_of(&tab).is_some_and(|web| page::current_url(&web).ends_with(path))
        };
        let arrives = |path: &str, before| {
            wait(60, || page::document_count(&tab) > before) && wait(60, || settled_on(path))
        };
        let ready = opened && window.is_some() && wait(60, || settled_on(first)) && {
            let before = page::document_count(&tab);
            page::load(&tab, &format!("{base}{second}"));
            arrives(second, before)
        };
        let steps: [(&str, bool, StepBy); 6] = [
            ("Back", false, |tab, _| page::go_back(tab)),
            ("Forward", true, |tab, _| page::go_forward(tab)),
            ("a swipe back", false, |_, web| {
                let _: Option<Retained<AnyObject>> = unsafe { msg_send![web, goBack] };
            }),
            ("a swipe forward", true, |_, web| {
                let _: Option<Retained<AnyObject>> = unsafe { msg_send![web, goForward] };
            }),
            ("a page's own step back", false, |tab, _| {
                page::evaluate(tab, "history.back()", Box::new(|_| {}));
            }),
            ("a page's own step forward", true, |tab, _| {
                page::evaluate(tab, "history.forward()", Box::new(|_| {}));
            }),
        ];
        let mut placed = ready;
        for (name, forward, step) in steps {
            let path = if forward { second } else { first };
            let web = page::web_of(&tab).expect("an open page");
            let target = history_entry(&web, if forward { 1 } else { -1 });
            page::forget_lost_step_waits_for_test();
            let before = page::document_count(&tab);
            page::hold_lost_step_waits_for_test();
            if placed {
                lose_kept_pages_at_the_next_decision();
                step(&tab, &web);
            }
            let lost = placed
                && wait(60, page::saw_lost_step_for_test)
                && page::document_count(&tab) == before;
            page::end_lost_step_waits_for_test();
            let came = lost && arrives(path, before);
            let entry = history_entry(&web, 0);
            placed = came
                && target.is_some()
                && entry.as_ref().map(Retained::as_ptr) == target.as_ref().map(Retained::as_ptr);
            if !placed {
                eprintln!("{name}: lost={lost}, came={came}, {}", load_state(&tab));
            }
            run.check(
                &format!("{name} shows its page after WebKit lost the copy it kept"),
                placed,
            );
        }
        page::close(&tab);
        if let Some(window) = window {
            let _: () = unsafe { msg_send![&*window, close] };
        }
    }

    fn a_lost_history_step_is_not_repeated_after_stop(run: &mut Run, base: &str) {
        let seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let tab = TabId::new("native-lost-step-stopped");
        let opened = page::open(spec(&tab, format!("{base}/strict"), &seen)).is_some();
        let window = host_in_window(&tab);
        let settled_on = |path: &str| {
            !services::page_loading(&tab)
                && page::web_of(&tab).is_some_and(|web| page::current_url(&web).ends_with(path))
        };
        let first = opened && window.is_some() && wait(60, || settled_on("/strict"));
        page::load(&tab, &format!("{base}/theme"));
        let ready = first && wait(60, || settled_on("/theme"));
        let shown = page::document_count(&tab);
        page::forget_lost_step_waits_for_test();
        page::hold_lost_step_waits_for_test();
        lose_kept_pages_at_the_next_decision();
        page::go_back(&tab);
        let stuck = ready && wait(60, page::saw_lost_step_for_test);
        page::stop(&tab);
        page::end_lost_step_waits_for_test();
        pump(Duration::from_secs(2));
        let stayed = page::document_count(&tab) == shown;
        if !stuck || !stayed {
            eprintln!("after Stop: stuck={stuck}, {}", load_state(&tab));
        }
        run.check("a lost step isn't repeated after Stop", stuck && stayed);
        page::close(&tab);
        if let Some(window) = window {
            let _: () = unsafe { msg_send![&*window, close] };
        }
    }

    fn after_stop_on_a_lost_step_back_and_forward_count_from_the_page_shown(
        run: &mut Run,
        base: &str,
    ) {
        let seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let tab = TabId::new("native-lost-step-left");
        let paths = ["/strict", "/theme", "/again", "/third"];
        let opened = page::open(spec(&tab, format!("{base}{}", paths[0]), &seen)).is_some();
        let window = host_in_window(&tab);
        let settled_on = |path: &str| {
            !services::page_loading(&tab)
                && page::web_of(&tab).is_some_and(|web| page::current_url(&web).ends_with(path))
        };
        let arrives = |path: &str, go: &dyn Fn()| {
            let before = page::document_count(&tab);
            go();
            wait(60, || {
                page::document_count(&tab) > before && settled_on(path)
            })
        };
        let mut ready = opened && window.is_some() && wait(60, || settled_on(paths[0]));
        for path in &paths[1..] {
            ready &= arrives(path, &|| page::load(&tab, &format!("{base}{path}")));
        }
        ready &= arrives(paths[2], &|| page::go_back(&tab));
        let back: fn(&TabId) = page::go_back;
        let forward: fn(&TabId) = page::go_forward;
        let swipe_back: fn(&TabId) = |tab| {
            let web = page::web_of(tab).expect("an open page");
            let _: Option<Retained<AnyObject>> = unsafe { msg_send![&*web, goBack] };
        };
        let swipe_forward: fn(&TabId) = |tab| {
            let web = page::web_of(tab).expect("an open page");
            let _: Option<Retained<AnyObject>> = unsafe { msg_send![&*web, goForward] };
        };
        let own_back: fn(&TabId) = |tab| page::evaluate(tab, "history.back()", Box::new(|_| {}));
        for (name, there, next, lands) in [
            ("Back, then Back", 1, back, 1),
            ("Back, then Forward", 1, forward, 3),
            ("Forward, then Back", 3, back, 1),
            ("Forward, then Forward", 3, forward, 3),
            ("Back, then a swipe back", 1, swipe_back, 1),
            ("Back, then a swipe forward", 1, swipe_forward, 3),
            ("Forward, then a swipe back", 3, swipe_back, 1),
            ("Back, then a page's own step back", 1, own_back, 1),
            ("Forward, then a page's own step back", 3, own_back, 1),
        ] {
            let (step, home) = if there == 1 {
                (back, forward)
            } else {
                (forward, back)
            };
            ready &= arrives(paths[there], &|| step(&tab));
            ready &= arrives(paths[2], &|| home(&tab));
            page::forget_lost_step_waits_for_test();
            page::hold_lost_step_waits_for_test();
            lose_kept_pages_at_the_next_decision();
            step(&tab);
            let stuck = ready && wait(60, page::saw_lost_step_for_test);
            page::stop(&tab);
            page::end_lost_step_waits_for_test();
            let web = page::web_of(&tab).expect("an open page");
            let offered = page::can_go_back(&web) && page::can_go_forward(&web);
            let ended = settled_on(paths[2]);
            let landed = arrives(paths[lands], &|| next(&tab));
            if !(stuck && ended && offered && landed) {
                eprintln!(
                    "{name}: stuck={stuck}, ended={ended}, offered={offered}, {}",
                    load_state(&tab)
                );
            }
            run.check(&format!("Stop ends a lost step: {name}"), stuck && ended);
            run.check(
                &format!("after that Stop, the next step counts from the page shown: {name}"),
                stuck && offered && landed,
            );
            let home = if lands == 1 { forward } else { back };
            ready &= landed && arrives(paths[2], &|| home(&tab));
        }
        page::close(&tab);
        if let Some(window) = window {
            let _: () = unsafe { msg_send![&*window, close] };
        }
    }

    fn a_history_step_over_a_running_load_keeps_its_place(
        run: &mut Run,
        base: &str,
        server: &Server,
    ) {
        type StepBy = fn(&TabId, &WKWebView);
        let seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let tab = TabId::new("native-history-step");
        let opened = page::open(spec(&tab, format!("{base}/strict"), &seen)).is_some();
        let window = host_in_window(&tab);
        let settled_on = |path: &str| {
            !services::page_loading(&tab)
                && page::web_of(&tab).is_some_and(|web| page::current_url(&web).ends_with(path))
        };
        let ready = opened && window.is_some() && wait(20, || settled_on("/strict"));
        let arrives = |path: &str, go: &dyn Fn()| {
            let before = page::document_count(&tab);
            go();
            wait(10, || {
                page::document_count(&tab) > before && settled_on(path)
            })
        };
        let other_site = format!("http://localhost:{}/pending", server.port);
        let steps: [(&str, bool, StepBy); 5] = [
            ("Back", false, |tab, _| page::go_back(tab)),
            ("Forward", true, |tab, _| page::go_forward(tab)),
            ("a swipe back", false, |_, web| {
                let _: Option<Retained<AnyObject>> = unsafe { msg_send![web, goBack] };
            }),
            ("a swipe forward", true, |_, web| {
                let _: Option<Retained<AnyObject>> = unsafe { msg_send![web, goForward] };
            }),
            ("a page's own step back", false, |tab, _| {
                page::evaluate(tab, "history.back()", Box::new(|_| {}));
            }),
        ];
        for (name, forward, step) in steps {
            let (first, second) = ("/restored-held", "/theme");
            let mut placed =
                ready && arrives(first, &|| page::load(&tab, &format!("{base}{first}")));
            placed &= arrives(second, &|| page::load(&tab, &format!("{base}{second}")));
            if forward {
                placed &= arrives(first, &|| page::go_back(&tab));
            }
            let web = page::web_of(&tab).expect("an open page");
            let target = history_entry(&web, if forward { 1 } else { -1 });
            let path = if forward { second } else { first };
            page::load(&tab, &other_site);
            let running = wait(10, || server.pending.lock().is_ok_and(|p| p.is_some()));
            if let Ok(mut requests) = server.requests.lock() {
                requests.remove(path);
            }
            let on_target = || {
                target.is_some()
                    && history_entry(&web, 0).as_ref().map(Retained::as_ptr)
                        == target.as_ref().map(Retained::as_ptr)
            };
            let before = event_count(&seen);
            page::take_load_events_for_test();
            let came = arrives(path, &|| step(&tab, &web));
            let kept = came && wait(5, || on_target() && settled_on(path));
            pump(Duration::from_millis(200));
            let kept = kept && on_target() && settled_on(path);
            if !kept {
                eprintln!("{name}: came={came}, {}", load_state(&tab));
            }
            run.check(
                &format!("{name} over a load from another site keeps the page's place in history"),
                placed && running && kept,
            );
            let reported = seen.lock().is_ok_and(|events| {
                let mut commits = events
                    .iter()
                    .skip(before)
                    .filter_map(|(_, event)| match event {
                        WebKitEvent::Committed { url, .. } => Some(url.ends_with(path)),
                        _ => None,
                    });
                commits.next() == Some(true) && commits.all(|right| right)
            });
            run.check(
                &format!(
                    "{name} over a running load reports only the address of the page it shows"
                ),
                reported,
            );
            if name == "Back" {
                let (asked, events) = (requested(server, path), page::take_load_events_for_test());
                if asked {
                    eprintln!(
                        "{name}: expected one step to the kept {path} and no request, saw a request after {events:?}"
                    );
                }
                run.check(
                    "Back over a running load shows an uncached page without asking for it again",
                    kept && !asked,
                );
                run.check(
                    "Forward after that goes to the page that was left",
                    arrives(second, &|| page::go_forward(&tab)),
                );
            }
            drop(server.pending.lock().expect("pending request").take());
        }
        page::close(&tab);
        if let Some(window) = window {
            let _: () = unsafe { msg_send![&*window, close] };
        }
    }

    fn the_site_is_asked_before_ardia_hears_of_the_start(asked: impl FnMut() -> bool) -> bool {
        let slow_turn = |slice| {
            one_run_loop_turn(slice);
            std::thread::sleep(Duration::from_millis(50));
        };
        crate::common::wait_until(Duration::from_secs(20), slow_turn, asked)
    }

    fn a_history_step_ends_a_load_whose_start_ardia_has_not_heard_of(
        run: &mut Run,
        base: &str,
        server: &Server,
    ) {
        type Act = fn(&TabId, &str);
        let seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let tab = TabId::new("native-step-before-start");
        let opened = page::open(spec(&tab, format!("{base}/strict"), &seen)).is_some();
        let window = host_in_window(&tab);
        let settled_on = |path: &str| {
            !services::page_loading(&tab)
                && page::web_of(&tab).is_some_and(|web| page::current_url(&web).ends_with(path))
        };
        let ready = opened && window.is_some() && wait(20, || settled_on("/strict"));
        let arrives = |path: &str, go: &dyn Fn()| {
            let before = page::document_count(&tab);
            go();
            wait(10, || {
                page::document_count(&tab) > before && settled_on(path)
            })
        };
        let other_site = format!("http://localhost:{}/pending", server.port);
        let asked = || server.pending.lock().is_ok_and(|request| request.is_some());
        let forget_request = || drop(server.pending.lock().expect("pending request").take());
        let typed: Act = |tab, url| page::load(tab, url);
        let followed: Act =
            |tab, url| page::evaluate(tab, &format!("location.href = {url:?}"), Box::new(|_| {}));
        let reloaded: Act = |tab, _| {
            HOLD_RESTORED.store(true, std::sync::atomic::Ordering::SeqCst);
            page::reload(tab, false);
        };
        let pages = ("/restored-held", "/theme");
        for (name, open, forward, (first, second)) in [
            ("Back over a typed address", typed, false, pages),
            ("Forward over a typed address", typed, true, pages),
            ("Back over a page's own link", followed, false, pages),
            ("Forward over a page's own link", followed, true, pages),
            (
                "Back over a reload of an address with a fragment",
                reloaded,
                false,
                ("/theme", "/restored-held#part"),
            ),
        ] {
            let path = if forward { second } else { first };
            let step = if forward {
                page::go_forward
            } else {
                page::go_back
            };
            let (mut before_start, mut right) = (0, ready);
            for _ in 0..12 {
                right &= arrives(first, &|| page::load(&tab, &format!("{base}{first}")));
                right &= arrives(second, &|| page::load(&tab, &format!("{base}{second}")));
                if forward {
                    right &= arrives(first, &|| page::go_back(&tab));
                }
                let web = page::web_of(&tab).expect("an open page");
                let target = history_entry(&web, if forward { 1 } else { -1 });
                forget_request();
                page::take_load_events_for_test();
                open(&tab, &other_site);
                let sent = the_site_is_asked_before_ardia_hears_of_the_start(asked);
                let started = page::load_started_for_test();
                page::take_load_events_for_test();
                if let Ok(mut requests) = server.requests.lock() {
                    requests.remove(path);
                }
                let came = arrives(path, &|| step(&tab));
                pump(Duration::from_millis(200));
                HOLD_RESTORED.store(false, std::sync::atomic::Ordering::SeqCst);
                let placed = target.is_some()
                    && history_entry(&web, 0).as_ref().map(Retained::as_ptr)
                        == target.as_ref().map(Retained::as_ptr);
                let events = page::take_load_events_for_test();
                let steps = events
                    .iter()
                    .filter(|event| event.starts_with("steps"))
                    .count();
                let again = requested(server, path);
                right &= sent && came && placed && settled_on(path) && steps == 1 && !again;
                if !right {
                    eprintln!(
                        "{name}: expected one step to the kept {path} and no request; saw sent={sent}, heard of the start={started}, came={came}, placed={placed}, requested={again}, {events:?}, {}",
                        load_state(&tab)
                    );
                    break;
                }
                before_start += usize::from(!started);
                if before_start == 3 {
                    break;
                }
            }
            if right && before_start < 3 {
                eprintln!("{name}: the start came first in all but {before_start} of 12 rounds");
            }
            run.check(
                &format!("{name} that the site knows of before Ardia steps once, to the kept page"),
                right && before_start == 3,
            );
        }
        forget_request();
        page::close(&tab);
        if let Some(window) = window {
            let _: () = unsafe { msg_send![&*window, close] };
        }
    }

    fn stops_between_question_and_start_end_the_load(
        tab: &TabId,
        load: impl Fn(),
        asked: impl Fn() -> bool,
        ended: impl Fn() -> bool,
    ) -> bool {
        let mut kept = 0;
        for _ in 0..12 {
            load();
            let sent = the_site_is_asked_before_ardia_hears_of_the_start(&asked);
            page::stop(tab);
            let waits = page::stop_waits_for_start_for_test(tab);
            if !sent || !ended() {
                eprintln!(
                    "request sent={sent}, Stop kept={waits}, after it: {}",
                    load_state(tab)
                );
                return false;
            }
            kept += usize::from(waits);
            if kept == 3 {
                return true;
            }
        }
        eprintln!("the start came before the Stop in all but {kept} of 12 rounds");
        false
    }

    fn a_refused_load_leaves_no_older_load_running(
        run: &mut Run,
        base: &str,
        server: &Server,
        tab: &TabId,
    ) {
        let start = format!("{base}/strict");
        let theme = format!("{base}/theme");
        let settled_on = |address: &str| {
            !services::page_loading(tab)
                && page::web_of(tab).is_some_and(|web| page::current_url(&web) == address)
        };
        let stays_on_start = |case: &str| {
            let stopped = wait(5, || settled_on(&start));
            pump(Duration::from_millis(300));
            let stayed = stopped && settled_on(&start);
            if !stayed {
                eprintln!("{case}: {}", load_state(tab));
            }
            stayed
        };
        let forget_request = || drop(server.pending.lock().expect("pending request").take());
        page::load(tab, &start);
        let ready = wait(10, || settled_on(&start));

        page::load(tab, &format!("http://localhost:{}/pending", server.port));
        let running = wait(10, || server.pending.lock().is_ok_and(|p| p.is_some()));
        pump(Duration::from_millis(300));
        page::load(tab, &theme);
        page::stop(tab);
        run.check(
            "Stop right after a newer address ends the older load that was running too",
            ready && running && stays_on_start("an older load"),
        );
        forget_request();

        let changing = a_redirect_is_changing_process(tab, base, server);
        page::stop(tab);
        let dropped = stays_on_start("a redirect");
        page::load(tab, &theme);
        page::stop(tab);
        run.check(
            "a stopped redirect doesn't show again after a newer address is stopped at once",
            changing && dropped && stays_on_start("a newer address after a redirect"),
        );
        forget_request();
        let documents = page::document_count(tab);
        page::load(tab, &start);
        run.check(
            "the next load after that finishes",
            wait(10, || {
                page::document_count(tab) > documents && settled_on(&start)
            }),
        );

        let ended_in_time = stops_between_question_and_start_end_the_load(
            tab,
            || {
                forget_request();
                if let Ok(mut requests) = server.requests.lock() {
                    requests.remove("/to-other-site");
                }
                page::load(tab, &format!("{base}/to-other-site"));
            },
            || requested(server, "/to-other-site"),
            || stays_on_start("a redirect stopped before its start"),
        );
        forget_request();
        run.check(
            "a Stop kept until a redirected load starts ends it",
            ended_in_time,
        );
    }

    fn a_refused_load_leaves_the_tab_as_it_was(
        run: &mut Run,
        base: &str,
        server: &Server,
        tab: &TabId,
        seen: &Seen,
    ) {
        let other_site = format!("http://localhost:{}", server.port);
        let settled_on = |address: &str| {
            !services::page_loading(tab)
                && page::web_of(tab).is_some_and(|web| page::current_url(&web) == address)
        };
        let commits = |address: &str, act: &dyn Fn()| {
            let before = page::document_count(tab);
            act();
            wait(10, || {
                page::document_count(tab) > before && settled_on(address)
            })
        };
        let start = format!("{base}/strict");
        let theme = format!("{base}/theme");
        let pending = format!("{other_site}/pending");
        let ready = commits(&start, &|| page::load(tab, &start));

        let (asked, told_before) = (pending_requests(server), event_count(seen));
        page::load(tab, &pending);
        page::stop(tab);
        let ended = wait(5, || settled_on(&start));
        run.check(
            "a tab stopped before WebKit asked tells Ardia it is idle on the page still there",
            ready
                && ended
                && wait(5, || {
                    last_navigation(seen, told_before).is_some_and(|told| {
                        !told.loading && told.url == start && told.title == "strict"
                    })
                }),
        );
        pump(Duration::from_millis(500));
        run.check(
            "a load stopped before WebKit asked never reaches the site or comes back",
            ended && pending_requests(server) == asked && settled_on(&start),
        );
        run.check(
            "Reload works after such a Stop",
            ended && commits(&start, &|| page::reload(tab, false)),
        );

        let evaluate = |script: &str| page::evaluate(tab, script, Box::new(|_| {}));
        evaluate(
            "const frame = document.createElement('iframe'); frame.src = '/framed'; document.body.append(frame);",
        );
        page::load(tab, &pending);
        page::stop(tab);
        run.check(
            "a frame that loads while a Stop is kept loads, and the Stop still ends its own load",
            wait(5, || requested(server, "/framed")) && wait(5, || settled_on(&start)),
        );
        page::load(tab, &pending);
        page::stop(tab);
        run.check(
            "a page's own link followed right after the Stop loads",
            commits(&theme, &|| evaluate("location.href = '/theme';")),
        );

        let elsewhere = format!("{other_site}/strict");
        let prepared = commits(&elsewhere, &|| page::load(tab, &elsewhere))
            && commits(&theme, &|| page::load(tab, &theme));
        page::go_back(tab);
        page::stop(tab);
        let history_is_back_on = |address: &str| {
            wait(5, || {
                settled_on(address)
                    && page::web_of(tab).is_some_and(|web| history_address(&web) == address)
            })
        };
        let stayed = history_is_back_on(&theme);
        if !stayed {
            eprintln!("after a stopped Back: {}", load_state(tab));
        }
        run.check(
            "a stopped Back leaves the history on the page still there",
            prepared && stayed,
        );
        run.check(
            "Back after a stopped Back goes to the page before",
            prepared && commits(&elsewhere, &|| page::go_back(tab)),
        );

        page::load(tab, &start);
        wait(10, || settled_on(&start));
        let forget_request = || drop(server.pending.lock().expect("pending request").take());
        let ended_in_time = stops_between_question_and_start_end_the_load(
            tab,
            || {
                forget_request();
                page::load(tab, &pending);
            },
            || server.pending.lock().is_ok_and(|request| request.is_some()),
            || wait(5, || settled_on(&start)),
        );
        forget_request();
        run.check(
            "a Stop after WebKit asked, before the start reaches Ardia, ends the load",
            ended_in_time,
        );
    }

    struct Backdrop {
        color: Rgba,
        size: [f64; 2],
    }

    fn backdrop_of(tab: &TabId) -> Option<Backdrop> {
        backdrop_on(page::view(tab)?)
    }

    fn backdrop_on(view: engine::NativeViewHandle) -> Option<Backdrop> {
        unsafe {
            let web: *mut AnyObject = view.0.cast();
            let layer: Option<Retained<AnyObject>> = msg_send![web, layer];
            let sublayers: Option<Retained<AnyObject>> = msg_send![&*layer?, sublayers];
            let sublayers = sublayers?;
            let count: usize = msg_send![&*sublayers, count];
            (0..count).find_map(|index| {
                let sublayer: Retained<AnyObject> = msg_send![&*sublayers, objectAtIndex: index];
                let name: Option<Retained<NSString>> = msg_send![&*sublayer, name];
                if name?.to_string() != "ardia.unpaintedBackdrop" {
                    return None;
                }
                let cg: *const objc2_core_graphics::CGColor =
                    msg_send![&*sublayer, backgroundColor];
                let color: Option<Retained<AnyObject>> =
                    msg_send![class!(NSColor), colorWithCGColor: cg];
                let srgb: Retained<AnyObject> = msg_send![class!(NSColorSpace), sRGBColorSpace];
                let color: Option<Retained<AnyObject>> =
                    msg_send![&*color?, colorUsingColorSpace: &*srgb];
                let color = color?;
                let frame: NSRect = msg_send![&*sublayer, frame];
                Some(Backdrop {
                    color: Rgba {
                        r: msg_send![&*color, redComponent],
                        g: msg_send![&*color, greenComponent],
                        b: msg_send![&*color, blueComponent],
                        a: msg_send![&*color, alphaComponent],
                    },
                    size: [frame.size.width, frame.size.height],
                })
            })
        }
    }

    fn backdrop_is(tab: &TabId, color: Rgba, size: Option<[f64; 2]>) -> bool {
        backdrop_matches(backdrop_of(tab), color, size)
    }

    fn backdrop_matches(shown: Option<Backdrop>, color: Rgba, size: Option<[f64; 2]>) -> bool {
        shown.is_some_and(|shown| {
            let close = |a: f64, b: f64, slack: f64| (a - b).abs() < slack;
            let shown_color = shown.color;
            [
                (shown_color.r, color.r),
                (shown_color.g, color.g),
                (shown_color.b, color.b),
                (shown_color.a, color.a),
            ]
            .into_iter()
            .all(|(a, b)| close(a, b, 0.01))
                && size.is_none_or(|[w, h]| {
                    close(shown.size[0], w, 1.0) && close(shown.size[1], h, 1.0)
                })
        })
    }

    fn a_peek_page_waits_for_its_first_paint_on_ardias_backdrop(
        run: &mut Run,
        base: &str,
        server: &Server,
    ) {
        let seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let tab = TabId::new("native-peek-backdrop");
        let light = Rgba {
            r: 0.95,
            g: 0.94,
            b: 0.93,
            a: 1.0,
        };
        let dark = Rgba {
            r: 0.14,
            g: 0.15,
            b: 0.16,
            a: 1.0,
        };
        HELD_OPEN.store(true, std::sync::atomic::Ordering::SeqCst);
        let mut peek = spec(&tab, format!("{base}/held"), &seen);
        peek.hidden_until_painted = false;
        peek.backdrop = Some(light);
        let opened = page::open(peek).is_some();
        let alpha = page::view(&tab).map(|view| unsafe {
            let alpha: f64 = msg_send![view.0.cast::<AnyObject>(), alphaValue];
            alpha
        });
        run.check(
            "a Peek's page shows before its first paint, over Ardia's backdrop color",
            opened && alpha == Some(1.0) && backdrop_is(&tab, light, None),
        );
        let window = host_in_window(&tab);
        if let Some(view) = page::view(&tab) {
            unsafe {
                let web: *mut AnyObject = view.0.cast();
                let _: () = msg_send![web, _setWindowOcclusionDetectionEnabled: false];
            }
        }
        let asked = wait(10, || {
            server
                .requests
                .lock()
                .is_ok_and(|requests| requests.contains("/held"))
        });
        run.check(
            "the backdrop stays and fills the page once it is in a window, while its navigation is pending",
            window.is_some() && asked && wait(5, || backdrop_is(&tab, light, Some([800.0, 600.0]))),
        );
        if let Some(view) = page::view(&tab) {
            unsafe {
                let web: *mut AnyObject = view.0.cast();
                let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(640.0, 480.0));
                let _: () = msg_send![web, setFrame: frame];
            }
        }
        run.check(
            "the backdrop follows the page when it is resized",
            wait(5, || backdrop_is(&tab, light, Some([640.0, 480.0]))),
        );
        page::recolor_backdrop(&tab, dark);
        run.check(
            "an appearance change recolors the backdrop of a page that hasn't painted",
            wait(5, || backdrop_is(&tab, dark, Some([640.0, 480.0]))),
        );
        HELD_OPEN.store(false, std::sync::atomic::Ordering::SeqCst);
        run.check(
            "the backdrop lifts once the page paints",
            wait(20, || backdrop_of(&tab).is_none()),
        );
        unsafe {
            let view: *mut AnyObject =
                page::view(&tab).map_or(std::ptr::null_mut(), |v| v.0.cast());
            if !view.is_null() {
                let _: () = msg_send![view, removeFromSuperview];
            }
            if let Some(window) = &window {
                let _: () = msg_send![&**window, close];
            }
        }
        page::close(&tab);
        a_held_old_webkit_page_takes_a_new_backdrop_color(run, base, light, dark);
    }

    fn a_held_old_webkit_page_takes_a_new_backdrop_color(
        run: &mut Run,
        base: &str,
        light: Rgba,
        dark: Rgba,
    ) {
        let seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let tab = TabId::new("native-held-backdrop");
        HELD_OPEN.store(true, std::sync::atomic::Ordering::SeqCst);
        let mut peek = spec(&tab, format!("{base}/held"), &seen);
        peek.hidden_until_painted = false;
        peek.backdrop = Some(dark);
        let opened = page::open(peek).is_some();
        let held = page::hold_retiring(&tab).is_some();
        let before = page::retiring_view(&tab).and_then(backdrop_on);
        page::recolor_backdrop(&tab, light);
        run.check(
            "a WebKit page held over a swap takes its window's new backdrop color",
            opened
                && held
                && page::view(&tab).is_none()
                && backdrop_matches(before, dark, None)
                && wait(5, || {
                    backdrop_matches(page::retiring_view(&tab).and_then(backdrop_on), light, None)
                }),
        );
        page::release_retiring(&tab);
        HELD_OPEN.store(false, std::sync::atomic::Ordering::SeqCst);
    }

    fn spelling_panel_built() -> bool {
        let Some(panel) = AnyClass::get(c"NSSpellingPanel") else {
            return false;
        };
        unsafe {
            let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
            let windows: Retained<AnyObject> = msg_send![&*app, windows];
            let count: usize = msg_send![&*windows, count];
            (0..count).any(|index| {
                let window: Retained<AnyObject> = msg_send![&*windows, objectAtIndex: index];
                msg_send![&*window, isKindOfClass: panel]
            })
        }
    }

    fn text_panel_items(tab: &TabId) -> Vec<(bool, String)> {
        let Some(view) = page::view(tab) else {
            return Vec::new();
        };
        [sel!(showGuessPanel:), sel!(orderFrontSubstitutionsPanel:)]
            .into_iter()
            .map(|action| unsafe {
                let web = &*view.0.cast::<AnyObject>();
                let item: Retained<AnyObject> = msg_send![class!(NSMenuItem), new];
                let _: () = msg_send![&*item, setTitle: &*NSString::from_str("Ardia's title")];
                let _: () = msg_send![&*item, setAction: action];
                let enabled: bool = msg_send![web, validateUserInterfaceItem: &*item];
                let title: Retained<NSString> = msg_send![&*item, title];
                (enabled, title.to_string())
            })
            .collect()
    }

    fn the_spelling_panel_is_built_only_when_opened(run: &mut Run, base: &str) {
        let seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let tab = TabId::new("native-spelling-panel");
        let opened = page::open(spec(&tab, format!("{base}/theme"), &seen)).is_some();
        let window = host_in_window(&tab);
        let loaded = wait(20, || {
            any(
                &seen,
                |event| matches!(event, WebKitEvent::Navigation(nav) if !nav.loading),
            )
        });
        let both =
            |enabled: bool, titles: [&str; 2]| titles.map(|title| (enabled, title.to_owned()));
        let kept = ["Ardia's title"; 2];
        let unbuilt = !spelling_panel_built();
        let outside = text_panel_items(&tab) == both(false, kept);
        let _ = evaluated_on(
            &tab,
            "const field = document.createElement('textarea'); document.body.append(field); field.focus(); post('result', '1')",
        );
        let inside = wait(5, || text_panel_items(&tab) == both(true, kept));
        run.check(
            "asking for the spelling items keeps their names, follows the field and builds no panel",
            opened && window.is_some() && loaded && unbuilt && outside && inside
                && !spelling_panel_built(),
        );
        unsafe {
            let checker: Retained<AnyObject> =
                msg_send![class!(NSSpellChecker), sharedSpellChecker];
            let _: Option<Retained<AnyObject>> = msg_send![&*checker, spellingPanel];
        }
        let shown = ["Show Spelling and Grammar", "Show Substitutions"];
        run.check(
            "once the panel exists, WebKit names the spelling items again",
            spelling_panel_built() && wait(5, || text_panel_items(&tab) == both(true, shown)),
        );
        unsafe {
            if let Some(view) = page::view(&tab) {
                let _: () = msg_send![view.0.cast::<AnyObject>(), removeFromSuperview];
            }
            if let Some(window) = window {
                let _: () = msg_send![&*window, close];
            }
        }
        page::close(&tab);
    }

    fn theme_removals_resample_the_page(run: &mut Run, base: &str) {
        let seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let tab = TabId::new("native-theme-removals");
        let opened = page::open(spec(&tab, format!("{base}/theme"), &seen)).is_some();
        let window = host_in_window(&tab);
        if let Some(view) = page::view(&tab) {
            unsafe {
                let web: *mut AnyObject = view.0.cast();
                let _: () = msg_send![web, _setWindowOcclusionDetectionEnabled: false];
            }
        }
        let has_theme = |expected: &str| {
            any(
                &seen,
                |event| matches!(event, WebKitEvent::Navigation(nav) if nav.theme_color.as_deref() == Some(expected)),
            )
        };
        let loaded_with_theme = || {
            any(
                &seen,
                |event| matches!(event, WebKitEvent::Navigation(nav) if !nav.loading && nav.theme_color.as_deref() == Some("#2E86DE")),
            )
        };
        run.check(
            "the theme fixture starts with its blue meta tint",
            opened && window.is_some() && wait(20, loaded_with_theme),
        );
        for (name, script, expected) in [
            (
                "removing the theme meta resamples the body tint",
                "document.querySelector('meta[name=\"theme-color\"]').remove(); post('result', '1')",
                "#1E5A3C",
            ),
            (
                "adding the theme meta restores the meta tint",
                "const meta = document.createElement('meta'); meta.name = 'theme-color'; meta.content = '#2E86DE'; document.head.append(meta); post('result', '1')",
                "#2E86DE",
            ),
            (
                "removing the head resamples the body tint",
                "document.head.remove(); post('result', '1')",
                "#1E5A3C",
            ),
            (
                "adding a head resumes watching its theme meta",
                "const head = document.createElement('head'); head.innerHTML = '<meta name=\"theme-color\" content=\"#D35400\">'; document.documentElement.prepend(head); post('result', '1')",
                "#D35400",
            ),
            (
                "removing meta from the new head resamples the body tint",
                "document.querySelector('meta[name=\"theme-color\"]').remove(); post('result', '1')",
                "#1E5A3C",
            ),
        ] {
            if let Ok(mut events) = seen.lock() {
                events.clear();
            }
            let evaluated = evaluated_on(&tab, script);
            let matched = evaluated.as_deref() == Some("1") && wait(5, || has_theme(expected));
            if !matched {
                let themes: Vec<_> = seen
                    .lock()
                    .map(|events| {
                        events
                            .iter()
                            .filter_map(|(_, event)| match event {
                                WebKitEvent::Navigation(nav) => Some(nav.theme_color.clone()),
                                _ => None,
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                eprintln!("{name}: evaluated {evaluated:?}, themes {themes:?}");
            }
            run.check(name, matched);
        }
        if let Some(window) = window {
            unsafe {
                if let Some(view) = page::view(&tab) {
                    let view: *mut AnyObject = view.0.cast();
                    let _: () = msg_send![view, removeFromSuperview];
                }
                let _: () = msg_send![&*window, close];
            }
        }
        page::close(&tab);
    }

    fn scratch_folder() -> PathBuf {
        std::env::temp_dir().join(format!("ardia-webkit-native-{}", std::process::id()))
    }

    fn save_tab_history(scratch: &Path, tab: &TabId, url: &str) {
        let hex = |text: &str| text.bytes().map(|b| format!("{b:02X}")).collect::<String>();
        let folder = scratch
            .join("Chromium")
            .join("WebKit Tab History")
            .join(format!("p{}", hex("native-test")));
        let _ = std::fs::create_dir_all(&folder);
        let saved = serde_json::json!({
            "version": 1,
            "url": url,
            "state": "bm90LWEtc2Vzc2lvbg==",
        });
        let _ = std::fs::write(folder.join(hex(tab.as_str())), saved.to_string());
    }

    fn requested(server: &Server, path: &str) -> bool {
        server.requests.lock().is_ok_and(|r| r.contains(path))
    }

    fn never_loaded(web: &AnyObject) -> bool {
        unsafe {
            let url: *mut AnyObject = msg_send![web, URL];
            let loading: bool = msg_send![web, isLoading];
            url.is_null() && !loading
        }
    }

    fn a_stop_before_a_restored_load_starts_ends_it(run: &mut Run, base: &str, server: &Server) {
        let tab = TabId::new("native-restored-stop");
        let address = format!("{base}/restored-held");
        let visits: Seen = Arc::new(Mutex::new(Vec::new()));
        let first = page::open(spec(&tab, format!("{base}/strict"), &visits)).is_some()
            && wait(10, titled(&visits, "strict"));
        page::load(&tab, &address);
        let visited = first && wait(10, titled(&visits, "restored-held"));
        page::close(&tab);
        page::flush_history();
        let rules_ready = wait(5, || {
            content_rules::state()["ready"].as_bool() == Some(true)
                && content_rules::loads_waiting() == 0
        });

        HOLD_RESTORED.store(true, std::sync::atomic::Ordering::SeqCst);
        let seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let opened = page::open(spec(&tab, address, &seen)).is_some();
        let sent = rules_ready && opened && content_rules::loads_waiting() == 0;
        let restored = page::web_of(&tab).is_some_and(|web| unsafe { web.canGoBack() });
        let loading = services::page_loading(&tab);
        page::stop(&tab);

        let asked = || server.pending.lock().is_ok_and(|held| held.is_some());
        let load_ended = || any(&seen, |e| matches!(e, WebKitEvent::PendingLoadEnded));
        let stopped = wait(10, || {
            !services::page_loading(&tab) && (asked() || load_ended())
        });
        let commits = page::document_count(&tab);
        let ended =
            visited && sent && restored && loading && stopped && page::has(&tab) && commits == 0;
        if !ended {
            let state = page::web_of(&tab).map(|web| unsafe {
                (
                    web.isLoading(),
                    web.estimatedProgress(),
                    page::current_url(&web),
                )
            });
            eprintln!(
                "restored Stop: visited {visited}, rules ready {rules_ready}, restore sent {sent}, can go back {restored}, loading before Stop {loading}, stopped {stopped}, commits {commits}, server asked {}, load ended {}, (isLoading, progress, URL) {state:?}",
                asked(),
                load_ended(),
            );
        }
        run.check(
            "Stop before a restored tab's load starts ends that load",
            ended,
        );
        HOLD_RESTORED.store(false, std::sync::atomic::Ordering::SeqCst);
        page::close(&tab);
        drop(server.pending.lock().expect("held restore").take());
    }

    fn open_restored_and_held(tab: &TabId, base: &str, server: &Server, seen: &Seen) -> bool {
        HOLD_RESTORED.store(false, std::sync::atomic::Ordering::SeqCst);
        drop(server.pending.lock().expect("held restore").take());
        let address = format!("{base}/restored-held");
        let visits: Seen = Arc::new(Mutex::new(Vec::new()));
        let first = page::open(spec(tab, format!("{base}/strict"), &visits)).is_some()
            && wait(10, titled(&visits, "strict"));
        page::load(tab, &address);
        let visited = first && wait(10, titled(&visits, "restored-held"));
        page::close(tab);
        page::flush_history();
        HOLD_RESTORED.store(true, std::sync::atomic::Ordering::SeqCst);
        let opened = page::open(spec(tab, address, seen)).is_some();
        visited
            && opened
            && content_rules::loads_waiting() == 0
            && services::page_loading(tab)
            && page::web_of(tab).is_some_and(|web| unsafe { web.canGoBack() })
    }

    fn a_restored_loads_stop_waits_only_for_its_own_start(
        run: &mut Run,
        base: &str,
        server: &Server,
    ) {
        let asked = || server.pending.lock().is_ok_and(|held| held.is_some());
        let seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let mut as_unstarted = false;
        let mut kept_and_ended = false;
        for round in 0..5 {
            let tab = TabId::new(format!("native-restored-progress-{round}"));
            let restored = open_restored_and_held(&tab, base, server, &seen);
            let web = page::web_of(&tab);
            let mut shown = Vec::new();
            let sent = the_site_is_asked_before_ardia_hears_of_the_start(|| {
                shown.extend(
                    web.as_ref()
                        .map(|web| unsafe { (web.isLoading(), web.estimatedProgress()) }),
                );
                asked()
            });
            page::stop(&tab);
            let kept = page::stop_waits_for_start_for_test(&tab);
            let stopped = wait(5, || !services::page_loading(&tab));
            pump(Duration::from_millis(300));
            let ended = restored
                && sent
                && stopped
                && !services::page_loading(&tab)
                && page::document_count(&tab) == 0;
            as_unstarted =
                restored && !shown.is_empty() && shown.iter().all(|shown| *shown == (true, 0.1));
            kept_and_ended = kept && ended;
            if !as_unstarted || !kept_and_ended {
                eprintln!(
                    "a restored load: shown {shown:?}, Stop kept={kept}, then {}",
                    load_state(&tab)
                );
            }
            page::close(&tab);
            if kept || !ended {
                break;
            }
        }
        run.check(
            "a restored load shows the progress of an unstarted load until it starts",
            as_unstarted,
        );
        run.check(
            "a Stop after a restored tab's site was asked, before its start reaches Ardia, ends the load",
            kept_and_ended,
        );

        let tab = TabId::new("native-restored-newer");
        let restored = open_restored_and_held(&tab, base, server, &seen);
        page::stop(&tab);
        let theme = format!("{base}/theme");
        page::load(&tab, &theme);
        run.check(
            "an address opened right after a Stop in a restored tab loads",
            restored
                && wait(10, || {
                    !services::page_loading(&tab)
                        && page::document_count(&tab) == 1
                        && page::web_of(&tab).is_some_and(|web| page::current_url(&web) == theme)
                }),
        );
        page::close(&tab);

        let tab = TabId::new("native-restored-crash");
        let seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let restored = open_restored_and_held(&tab, base, server, &seen);
        page::stop(&tab);
        let web = page::web_of(&tab);
        let process = || {
            web.as_ref().map_or(0, |web| {
                let id: i32 = unsafe { msg_send![&**web, _webProcessIdentifier] };
                id
            })
        };
        let launched =
            crate::common::wait_until(Duration::from_secs(10), one_run_loop_turn, || process() > 0);
        let unstarted = page::stop_waits_for_start_for_test(&tab);
        let killed = launched
            && std::process::Command::new("/bin/kill")
                .args(["-9", &process().to_string()])
                .status()
                .is_ok_and(|status| status.success());
        let crashed = killed && wait(10, || any(&seen, |e| matches!(e, WebKitEvent::Crashed)));
        HOLD_RESTORED.store(false, std::sync::atomic::Ordering::SeqCst);
        let reloaded = web.is_some_and(|web| unsafe { web.reload() }.is_some());
        let loads = wait(10, || page::document_count(&tab) == 1);
        if !loads {
            eprintln!(
                "a crashed restore: restored {restored}, launched {launched}, unstarted {unstarted}, crashed {crashed}, reloaded {reloaded}, {}",
                load_state(&tab)
            );
        }
        run.check(
            "a Stop kept for a restored load is forgotten when its page crashes",
            restored && unstarted && crashed && reloaded && loads,
        );
        page::close(&tab);
        drop(server.pending.lock().expect("held restore").take());
    }

    fn reload_loads_a_tab_left_without_a_page(run: &mut Run, base: &str, server: &Server) {
        let hold = |on| HOLD_RESTORED.store(on, std::sync::atomic::Ordering::SeqCst);
        let asked = || server.pending.lock().is_ok_and(|held| held.is_some());
        let release = || drop(server.pending.lock().expect("held page").take());
        let stopped_mid_load = |tab: &TabId| {
            let documents = page::document_count(tab);
            let sent = wait(10, asked);
            page::stop(tab);
            let ended = wait(10, || !services::page_loading(tab));
            release();
            sent && ended && page::document_count(tab) == documents
        };
        let address = format!("{base}/restored-held");
        let typed = format!("{base}/pending");
        let keeps_to_typed = |tab: &TabId| {
            page::load(tab, &typed);
            let sent = wait(10, asked);
            let first = server.pending.lock().expect("held page").take();
            page::reload(tab, false);
            let again = sent && stopped_mid_load(tab);
            drop(first);
            page::reload(tab, false);
            again && stopped_mid_load(tab)
        };

        let empty = TabId::new("native-reload-empty");
        let view = page::open(spec(&empty, String::new(), &Seen::default()));
        page::reload(&empty, false);
        run.check(
            "Reload leaves a tab that was never given an address idle",
            view.is_some_and(|view| never_loaded(unsafe { &*view.0.cast::<AnyObject>() }))
                && content_rules::loads_waiting() == 0,
        );
        page::close(&empty);

        let tab = TabId::new("native-reload-stopped");
        let seen = Seen::default();
        hold(true);
        page::open(spec(&tab, address.clone(), &seen));
        let stopped = stopped_mid_load(&tab);
        page::reload(&tab, false);
        run.check(
            "Reload asks again for a first load that was stopped",
            stopped && wait(10, asked),
        );
        let first = server.pending.lock().expect("held page").take();
        page::reload(&tab, false);
        run.check(
            "Reload pressed again mid-load asks again, and Stop still ends that load",
            first.is_some() && stopped_mid_load(&tab),
        );
        drop(first);
        hold(false);

        page::load(&tab, &format!("{base}/strict"));
        let loaded = wait(10, titled(&seen, "strict"));
        page::load(&tab, &typed);
        let typed_stopped = stopped_mid_load(&tab);
        let crash = || {
            let crashes = || {
                seen.lock().map_or(0, |events| {
                    let crashed = |e: &&(TabId, WebKitEvent)| matches!(e.1, WebKitEvent::Crashed);
                    events.iter().filter(crashed).count()
                })
            };
            let before = crashes();
            let pid: i32 = page::web_of(&tab)
                .map_or(0, |web| unsafe { msg_send![&*web, _webProcessIdentifier] });
            pid > 1
                && std::process::Command::new("/bin/kill")
                    .args(["-9", &pid.to_string()])
                    .status()
                    .is_ok_and(|status| status.success())
                && wait(10, || crashes() > before)
        };
        let crashed = crash();
        let documents = page::document_count(&tab);
        page::reload(&tab, false);
        page::reload(&tab, false);
        let back = wait(10, || {
            page::document_count(&tab) > documents && !services::page_loading(&tab)
        });
        run.check(
            "Reload pressed twice after a crash loads the crashed page, not an address stopped before it",
            loaded
                && typed_stopped
                && crashed
                && back
                && services::page_url(&tab) == Some(format!("{base}/strict")),
        );
        run.check(
            "Reload after a crash keeps to an address typed since, mid-load and once stopped",
            crash() && keeps_to_typed(&tab),
        );
        page::close(&tab);

        let tab = TabId::new("native-reload-restored");
        let visits = Seen::default();
        page::open(spec(&tab, format!("{base}/strict"), &visits));
        let mut visited = wait(10, titled(&visits, "strict"));
        page::load(&tab, &address);
        visited &= wait(10, titled(&visits, "restored-held"));
        page::close(&tab);
        page::flush_history();
        let seen = Seen::default();
        hold(true);
        page::open(spec(&tab, address.clone(), &seen));
        let stopped = stopped_mid_load(&tab);
        hold(false);
        page::reload(&tab, false);
        run.check(
            "Reload loads a restored tab that was stopped",
            visited && stopped && wait(10, titled(&seen, "restored-held")),
        );
        run.check(
            "that Reload adds no second Back entry",
            page::document_count(&tab) == 1
                && page::pages_before(&tab) == [format!("{base}/strict")],
        );
        page::close(&tab);
        page::flush_history();
        hold(true);
        page::open(spec(&tab, address, &seen));
        let stopped = stopped_mid_load(&tab);
        hold(false);
        run.check(
            "Reload in a restored tab with no page keeps to an address typed since, mid-load and once stopped",
            stopped && page::pages_before(&tab).len() == 1 && keeps_to_typed(&tab),
        );
        page::close(&tab);
    }

    fn a_page_left_on_screen_leaves_its_reopened_tab_alone(run: &mut Run, base: &str) {
        use app::webkit::{page_events, permissions};
        let tab = TabId::new("native-left");
        let details = serde_json::json!({ "secure": true });
        let first = Seen::default();
        let opened = page::open(spec(&tab, format!("{base}/strict"), &first)).is_some();
        page_events::remember_security(&tab, details.clone());
        let web = page::web_of(&tab);
        let left = page::leave(&tab);
        let deaf = web.is_some_and(|web| unsafe {
            let opens_windows: *mut AnyObject = msg_send![&*web, UIDelegate];
            opens_windows.is_null()
        });
        run.check("it can't open a window any more", deaf);
        run.check(
            "a closed WebKit page kept on screen gives up its tab at once",
            opened && left.is_some() && !page::has(&tab) && page_events::security(&tab).is_none(),
        );
        let again = Seen::default();
        let reopened = page::open(spec(&tab, format!("{base}/strict"), &again)).is_some();
        page_events::remember_security(&tab, details.clone());
        let answered = Arc::new(Mutex::new(false));
        let asked = {
            let answered = Arc::clone(&answered);
            permissions::hold_display(&tab, Box::new(move |_| *answered.lock().unwrap() = true))
                .is_ok()
        };
        if let Some(left) = left {
            page::close_left(left);
        }
        run.check(
            "letting that page go keeps the reopened tab's page, security details and permission question",
            reopened
                && asked
                && page::has(&tab)
                && page_events::security(&tab) == Some(details)
                && !*answered.lock().unwrap(),
        );
        page::close(&tab);
        run.check(
            "closing the reopened tab answers its own question",
            *answered.lock().unwrap() && page_events::security(&tab).is_none(),
        );
    }

    fn titled<'a>(seen: &'a Seen, title: &'static str) -> impl FnMut() -> bool + 'a {
        move || {
            any(
                seen,
                |e| matches!(e, WebKitEvent::Navigation(n) if n.title == title && !n.loading),
            )
        }
    }

    fn answers_stay_with_the_asked_origin(base: &str, live: &str) -> bool {
        use engine::{BrowserEngine, MockBrowserEngine};
        use state::actions::Action;
        use state::ids::IdGen;
        use state::persistence::session::{LoadOptions, SessionData};
        use state::windows::WindowKind;
        use state::{BrowserState, BrowserStore};
        use ui::UiHost;
        let store = Arc::new(BrowserStore::in_memory(
            BrowserState::from_session(
                SessionData::fresh(LoadOptions::default()),
                1_795_000_000_000,
            ),
            IdGen::with_launch("native-s6"),
        ));
        let mock = Arc::new(MockBrowserEngine::started());
        mock.set_service_handler("ac_site_settings_get", |_, _| {
            Ok(serde_json::json!({ "popups": { "value": "allow", "isDefault": false } }))
        });
        let engine: Arc<dyn BrowserEngine> = mock;
        let app = app::AppCoordinator::new(store, engine, app::CoordinatorConfig::default());
        app.set_waker(|| {});
        app.start();
        app.pump();
        let Ok(outcome) = app.dispatch_action(Action::OpenWindow {
            kind: WindowKind::Main,
            profile: None,
            url: Some("https://s6-stored.example/".into()),
            frame: None,
        }) else {
            return false;
        };
        app.pump();
        let state = app.store().snapshot();
        let Some(tab) = outcome
            .window
            .and_then(|w| state.active_tab(w.as_str()).map(|t| t.id.clone()))
        else {
            return false;
        };
        let seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let opened = page::open(spec(&tab, format!("{base}/"), &seen)).is_some();
        let mut loaded_index = titled(&seen, "Native test");
        let loaded = opened
            && wait(20, || {
                app.pump();
                app.poll_parked();
                loaded_index()
            });
        app.send(ui::HostCommand::RefreshSitePanel(tab.clone()));
        let queried = state
            .tab(tab.as_str())
            .map(|t| state.engine_profile(&t.profile_id))
            .unwrap_or_default();
        let asked = wait(5, || {
            app.pump();
            app.poll_parked();
            app::webkit::site_answers::answer(&queried, "https://s6-stored.example", "popups")
                == Some(true)
        });
        let view_profile =
            app::webkit::site_answers::answer("native-test", "https://s6-stored.example", "popups");
        let leaked = app::webkit::site_answers::answer(&queried, live, "popups").or(
            app::webkit::site_answers::answer("native-test", live, "popups"),
        );
        page::close(&tab);
        for profile in [queried.as_str(), "native-test"] {
            for origin in [live, "https://s6-stored.example"] {
                app::webkit::site_answers::note(profile, origin, "popups", None);
            }
        }
        eprintln!(
            "loaded {loaded}, asked profile and origin {asked:?}, the view's own profile {view_profile:?}, live origin {leaked:?}"
        );
        loaded && asked && view_profile.is_none() && leaked.is_none()
    }

    fn poll_ready<T>(
        work: &mut futures::future::LocalBoxFuture<'static, T>,
        seconds: u64,
    ) -> Option<T> {
        let waker = futures::task::noop_waker();
        let mut cx = std::task::Context::from_waker(&waker);
        let mut result = None;
        wait(seconds, || {
            if let std::task::Poll::Ready(value) = work.as_mut().poll(&mut cx) {
                result = Some(value);
            }
            result.is_some()
        });
        result
    }

    fn a_clear_cancels_a_carry_write_in_flight(origin: &str, tab: &TabId) -> bool {
        use app::webkit::site_data::{self, PageCookie, StorageChange, native};
        let profile = "native-test";
        let epoch = site_data::clear_epoch(profile);
        let cookie = PageCookie {
            name: "s31".into(),
            value: "late".into(),
            domain: "127.0.0.1".into(),
            path: "/".into(),
            session: true,
            ..PageCookie::default()
        };
        let mut storage = std::collections::BTreeMap::new();
        storage.insert(
            origin.to_owned(),
            StorageChange {
                set: vec![("s31".into(), "late".into())],
                remove: Vec::new(),
                remove_if: Vec::new(),
            },
        );
        let mut late = native::write(profile, epoch, vec![cookie], Vec::new(), storage, None);
        let early = poll_ready(&mut late, 0);
        let mut clearing = site_data::begin_site_data_clear(profile);
        let drained = poll_ready(&mut clearing, 5);
        let written = poll_ready(&mut late, 5);
        site_data::end_site_data_clear(None, profile, true, false);
        let mut check = native::read(profile, &["127.0.0.1".to_owned()], &[origin.to_owned()]);
        let after = poll_ready(&mut check, 10).flatten();
        let landed_cookie = after
            .as_ref()
            .is_some_and(|read| read.cookies.iter().any(|c| c.name == "s31"));
        let landed_storage = after.as_ref().is_some_and(|read| {
            read.storage
                .values()
                .flatten()
                .any(|items| items.iter().any(|(k, _)| k == "s31"))
        });
        let page_cookie = cookie_of(tab);
        eprintln!(
            "s31 early {:?} drained {drained:?} written {:?} cookie {landed_cookie} storage {landed_storage} page {page_cookie:?}",
            early.is_some(),
            written.as_ref().map(Option::is_some)
        );
        early.is_none()
            && drained == Some(true)
            && written == Some(None)
            && after.is_some()
            && !landed_cookie
            && !landed_storage
    }

    fn a_carry_write_whose_move_went_stale_never_lands() -> bool {
        use app::webkit::site_data::{self, PageCookie, native};
        let profile = "native-test";
        let epoch = site_data::clear_epoch(profile);
        let cookie = PageCookie {
            name: "stale-move".into(),
            value: "late".into(),
            domain: "127.0.0.1".into(),
            path: "/".into(),
            session: true,
            ..PageCookie::default()
        };
        let stale = std::rc::Rc::new(std::cell::Cell::new(false));
        let watched = std::rc::Rc::clone(&stale);
        let still: site_data::StillWanted = std::rc::Rc::new(move || !watched.get());
        let mut write = native::write(
            profile,
            epoch,
            vec![cookie],
            Vec::new(),
            std::collections::BTreeMap::new(),
            Some(still),
        );
        let early = poll_ready(&mut write, 0);
        stale.set(true);
        let written = poll_ready(&mut write, 5);
        let mut check = native::read(profile, &["127.0.0.1".to_owned()], &[]);
        let after = poll_ready(&mut check, 10).flatten();
        let landed = after
            .as_ref()
            .is_some_and(|read| read.cookies.iter().any(|c| c.name == "stale-move"));
        eprintln!(
            "stale-move early {:?} written {:?} read {} landed {landed}",
            early.is_some(),
            written.as_ref().map(Option::is_some),
            after.is_some()
        );
        early.is_none() && written == Some(None) && after.is_some() && !landed
    }

    fn a_storage_write_whose_move_went_stale_while_loading_never_runs(origin: &str) -> bool {
        use app::webkit::site_data::{self, StorageChange, native};
        let profile = "native-test-cold-reader";
        native::close(profile);
        let epoch = site_data::clear_epoch(profile);
        let asked = std::rc::Rc::new(std::cell::Cell::new(0u32));
        let counted = std::rc::Rc::clone(&asked);
        let still: site_data::StillWanted = std::rc::Rc::new(move || {
            counted.set(counted.get() + 1);
            counted.get() <= 2
        });
        let mut storage = std::collections::BTreeMap::new();
        storage.insert(
            origin.to_owned(),
            StorageChange {
                set: vec![("stale-storage".into(), "late".into())],
                remove: Vec::new(),
                remove_if: Vec::new(),
            },
        );
        let mut write = native::write(profile, epoch, Vec::new(), Vec::new(), storage, Some(still));
        let written = poll_ready(&mut write, 10).flatten();
        let mut check = native::read(profile, &[], &[origin.to_owned()]);
        let after = poll_ready(&mut check, 10).flatten();
        let landed = after.as_ref().is_some_and(|read| {
            read.storage
                .values()
                .flatten()
                .any(|items| items.iter().any(|(k, _)| k == "stale-storage"))
        });
        eprintln!(
            "stale-storage asked {} stored {:?} read {} landed {landed}",
            asked.get(),
            written.as_ref().map(|w| w.storage),
            after.is_some()
        );
        asked.get() >= 3 && after.is_some() && !landed
    }

    fn clipboard_guarded(web: &WKWebView) -> bool {
        let guard = NSString::from_str(site_settings::CLIPBOARD_GUARD);
        let controller = unsafe { web.configuration().userContentController() };
        unsafe { controller.userScripts() }
            .iter()
            .any(|script| unsafe { script.source() }.isEqualToString(&guard))
    }

    fn page_on(mtm: MainThreadMarker, controller: &WKUserContentController) -> Retained<WKWebView> {
        unsafe {
            let config = WKWebViewConfiguration::new(mtm);
            config.setUserContentController(controller);
            let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(100.0, 100.0));
            WKWebView::initWithFrame_configuration(WKWebView::alloc(mtm), frame, &config)
        }
    }

    fn apply_settings(mtm: MainThreadMarker, web: &WKWebView, profile: &str, url: &str) -> bool {
        let applied = Arc::new(Mutex::new(false));
        let done = applied.clone();
        let preferences = unsafe { WKWebpagePreferences::new(mtm) };
        site_settings::apply(
            web,
            &preferences,
            profile,
            url,
            Box::new(move || {
                if let Ok(mut done) = done.lock() {
                    *done = true;
                }
            }),
        );
        wait(5, || applied.lock().is_ok_and(|done| *done))
    }

    fn a_page_at_a_closed_pages_address_still_gets_the_clipboard_guard() -> Option<bool> {
        let mtm = MainThreadMarker::new()?;
        let profile = "clip@native-clipboard";
        let url = "https://clipboard.example/";
        site_settings::set_private_choice(profile, url.trim_end_matches('/'), "clipboard", "block");
        let (first_guarded, freed, previous) = objc2::rc::autoreleasepool(|_| {
            let controller = unsafe { WKUserContentController::new(mtm) };
            let web = page_on(mtm, &controller);
            let guarded = apply_settings(mtm, &web, profile, url) && clipboard_guarded(&web);
            let shown = unsafe { web.configuration().userContentController() };
            (
                guarded,
                Retained::as_ptr(&shown) as usize,
                objc2::rc::Weak::from_retained(&shown),
            )
        });
        if !first_guarded || !wait(5, || previous.load().is_none()) {
            site_settings::end_private_session("native-clipboard");
            return Some(false);
        }
        let mut held = Vec::new();
        let reused = (0..20_000).find_map(|_| {
            let controller = unsafe { WKUserContentController::new(mtm) };
            if Retained::as_ptr(&controller) as usize == freed {
                return Some(controller);
            }
            held.push(controller);
            None
        });
        let outcome = reused.map(|controller| {
            let web = page_on(mtm, &controller);
            let shown = unsafe { web.configuration().userContentController() };
            Retained::as_ptr(&shown) as usize == freed
                && apply_settings(mtm, &web, profile, url)
                && clipboard_guarded(&web)
        });
        site_settings::end_private_session("native-clipboard");
        outcome
    }

    fn turning_the_clipboard_guard_off_keeps_the_pages_other_scripts() -> Option<bool> {
        let mtm = MainThreadMarker::new()?;
        let profile = "clip@native-clipboard-off";
        let url = "https://clipboard-off.example/";
        let origin = url.trim_end_matches('/');
        let controller = unsafe { WKUserContentController::new(mtm) };
        let web = page_on(mtm, &controller);
        let shown = unsafe { web.configuration().userContentController() };
        let kept = |source: &str| unsafe {
            WKUserScript::initWithSource_injectionTime_forMainFrameOnly(
                WKUserScript::alloc(mtm),
                &NSString::from_str(source),
                WKUserScriptInjectionTime::AtDocumentEnd,
                true,
            )
        };
        let before = kept("window.ardiaKeptBefore = 1");
        unsafe { shown.addUserScript(&before) };
        site_settings::set_private_choice(profile, origin, "clipboard", "block");
        let on = apply_settings(mtm, &web, profile, url) && clipboard_guarded(&web);
        let after = kept("window.ardiaKeptAfter = 1");
        unsafe { shown.addUserScript(&after) };
        site_settings::set_private_choice(profile, origin, "clipboard", "ask");
        let off = apply_settings(mtm, &web, profile, url) && !clipboard_guarded(&web);
        let left: Vec<usize> = unsafe { shown.userScripts() }
            .iter()
            .map(|script| Retained::as_ptr(&script) as usize)
            .collect();
        let expected = vec![
            Retained::as_ptr(&before) as usize,
            Retained::as_ptr(&after) as usize,
        ];
        site_settings::end_private_session("native-clipboard-off");
        Some(on && off && left == expected)
    }

    type Group = (&'static str, fn(&mut Run, &str, &Server));

    macro_rules! groups {
        ($($name:ident($($given:ident),*)),* $(,)?) => {
            &[$((stringify!($name), |run, base, server| {
                let _ = (base, server);
                groups!(@call $name(run, base, server) $($given)*)
            })),*]
        };
        (@call $name:ident($run:ident, $base:ident, $server:ident) base) => { $name($run, $base) };
        (@call $name:ident($run:ident, $base:ident, $server:ident) base server) => { $name($run, $base, $server) };
    }

    fn page_behind(tab: &TabId) -> Option<String> {
        let web = page::web_of(tab)?;
        let entry = history_entry(&web, -1)?;
        let url: Option<Retained<AnyObject>> = unsafe { msg_send![&*entry, URL] };
        let url = url?;
        let text: Option<Retained<NSString>> = unsafe { msg_send![&*url, absoluteString] };
        text.map(|text| text.to_string())
    }

    fn a_tab_opened_again_before_its_history_is_written_keeps_its_back_list(
        run: &mut Run,
        base: &str,
    ) {
        let tab = TabId::new("native-woken-early");
        let hex = app::webkit::page_text::hex_upper;
        let third = format!("{base}/third");
        let landed = |seen: &Seen, back: bool| {
            any(seen, |e| {
                matches!(e, WebKitEvent::Navigation(n)
                    if n.url == third && !n.loading && n.can_go_back == back)
            })
        };
        let in_the_way = scratch_folder()
            .join("Chromium")
            .join("WebKit Tab History")
            .join(format!("p{}", hex("native-test")))
            .join(format!("{}.partial", hex(tab.as_str())));
        let blocked = std::fs::create_dir_all(&in_the_way).is_ok();
        let slept: Seen = Arc::new(Mutex::new(Vec::new()));
        let first = page::open(spec(&tab, format!("{base}/strict"), &slept)).is_some()
            && wait(10, titled(&slept, "strict"));
        page::load(&tab, &third);
        let visited = first && wait(10, || landed(&slept, true));
        run.check(
            "sleep refuses an address that would skip this list on wake",
            visited && !page::prepare_sleep(&tab, &format!("{base}/strict")) && page::has(&tab),
        );
        let prepared = page::prepare_sleep(&tab, &third);
        page::close(&tab);
        page::flush_history();
        let woken: Seen = Arc::new(Mutex::new(Vec::new()));
        run.check(
            "a tab opened again before its history could be written keeps its Back list",
            blocked
                && visited
                && prepared
                && page::open(spec(&tab, third.clone(), &woken)).is_some()
                && wait(15, || landed(&woken, true))
                && page_behind(&tab).is_some_and(|url| url == format!("{base}/strict")),
        );
        let _ = std::fs::remove_dir(&in_the_way);
        page::close(&tab);
    }

    fn a_private_tab_keeps_its_back_list_in_memory_until_its_window_closes(
        run: &mut Run,
        base: &str,
    ) {
        let tab = TabId::new("native-private-sleep");
        let profile = "native-window@native-private";
        let third = format!("{base}/third");
        let private = |url: String, seen: &Seen| PageSpec {
            private: true,
            profile: profile.into(),
            ..spec(&tab, url, seen)
        };
        let landed = |seen: &Seen, back: bool| {
            any(seen, |e| {
                matches!(e, WebKitEvent::Navigation(n)
                    if n.url == third && !n.loading && n.can_go_back == back)
            })
        };
        let slept: Seen = Arc::new(Mutex::new(Vec::new()));
        let first = page::open(private(format!("{base}/strict"), &slept)).is_some()
            && wait(10, titled(&slept, "strict"));
        page::load(&tab, &third);
        let visited = first && wait(10, || landed(&slept, true));
        run.check(
            "private sleep refuses an address that would skip this list on wake",
            visited && !page::prepare_sleep(&tab, &format!("{base}/strict")) && page::has(&tab),
        );
        let prepared = page::prepare_sleep(&tab, &third);
        page::close(&tab);
        page::flush_history();
        let woken: Seen = Arc::new(Mutex::new(Vec::new()));
        run.check(
            "a private tab that slept keeps its Back list",
            visited
                && prepared
                && page::open(private(third.clone(), &woken)).is_some()
                && wait(15, || landed(&woken, true)),
        );
        run.check(
            "a successful private restoration makes room for the next sleep",
            page::prepare_sleep(&tab, &third),
        );
        page::close(&tab);
        let replacement = Seen::default();
        let replaced = page::open(private(format!("{base}/strict"), &replacement)).is_some()
            && wait(10, titled(&replacement, "strict"));
        page::load(&tab, &third);
        run.check(
            "a different page committed during private wake can sleep again",
            replaced
                && wait(10, || landed(&replacement, true))
                && page::prepare_sleep(&tab, &third),
        );
        page::close(&tab);
        let ordinary = TabId::new("native-ordinary-sleep");
        let seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let opened = page::open(spec(&ordinary, format!("{base}/strict"), &seen)).is_some()
            && wait(10, titled(&seen, "strict"));
        page::close(&ordinary);
        page::flush_history();
        let hex = app::webkit::page_text::hex_upper;
        let saved = scratch_folder().join("Chromium").join("WebKit Tab History");
        let of = |profile: &str| saved.join(format!("p{}", hex(profile)));
        let written = of("native-test").join(hex(ordinary.as_str())).exists();
        run.check(
            "a private tab's list is never written, and an ordinary tab's is",
            visited && opened && written && !of(profile).exists() && !of("native-private").exists(),
        );
        page::end_private_session(profile);
        let after: Seen = Arc::new(Mutex::new(Vec::new()));
        run.check(
            "a private tab's list is gone once its window closed",
            visited
                && page::open(private(third.clone(), &after)).is_some()
                && wait(15, || landed(&after, false)),
        );
        page::close(&tab);
        page::end_private_session(profile);
    }

    fn clearing_history_reaches_the_sleeping_and_open_tabs_of_private_windows(
        run: &mut Run,
        base: &str,
    ) {
        let profile = "native-window@native-private-clear";
        let sibling = "native-other-window@native-private-clear";
        let third = format!("{base}/third");
        let private = |tab: &TabId, profile: &str, url: String, seen: &Seen| PageSpec {
            private: true,
            profile: profile.into(),
            ..spec(tab, url, seen)
        };
        let landed = |seen: &Seen, back: bool| {
            any(seen, |e| {
                matches!(e, WebKitEvent::Navigation(n)
                    if n.url == third && !n.loading && n.can_go_back == back)
            })
        };
        let visit = |tab: &TabId, profile: &str| {
            let seen: Seen = Arc::new(Mutex::new(Vec::new()));
            let first = page::open(private(tab, profile, format!("{base}/strict"), &seen))
                .is_some()
                && wait(10, titled(&seen, "strict"));
            page::load(tab, &third);
            first && wait(10, || landed(&seen, true))
        };
        let wakes = |tab: &TabId, profile: &str, back: bool| {
            let seen: Seen = Arc::new(Mutex::new(Vec::new()));
            let woke = page::open(private(tab, profile, third.clone(), &seen)).is_some()
                && wait(15, || landed(&seen, back));
            page::close(tab);
            woke
        };
        let clear = |profile: &str, history: bool, since_ms: Option<f64>| {
            let (done, cleared) = std::sync::mpsc::channel();
            page::clear_browsing_data(
                profile,
                history,
                !history,
                false,
                since_ms,
                Box::new(move |ok| {
                    let _ = done.send(ok);
                }),
            );
            wait(10, || cleared.try_recv() == Ok(true))
        };
        let [asleep, neighbour, open] = [
            "native-clear-asleep",
            "native-clear-neighbour",
            "native-clear-open",
        ]
        .map(TabId::new);
        let slept = visit(&asleep, profile);
        page::close(&asleep);
        let slept_too = visit(&neighbour, sibling);
        page::close(&neighbour);
        let still_open = visit(&open, profile);
        let cleared = clear(profile, true, None);
        page::close(&open);
        run.check(
            "clearing a private window's history drops a sleeping tab's Back list",
            slept && cleared && wakes(&asleep, profile, false),
        );
        run.check(
            "and the list of a sleeping tab in another window of the same private session",
            slept_too && cleared && wakes(&neighbour, sibling, false),
        );
        run.check(
            "a private tab that was open during the clear sleeps without its old list",
            still_open && cleared && wakes(&open, profile, false),
        );
        let slept = visit(&asleep, profile);
        page::close(&asleep);
        let still_open = visit(&open, profile);
        let cleared = clear("native-private-clear", true, None);
        page::close(&open);
        run.check(
            "clearing an ordinary window's history drops the Back list of its profile's sleeping private tab",
            slept && cleared && wakes(&asleep, profile, false),
        );
        run.check(
            "and of its private tab that was open during the clear",
            still_open && cleared && wakes(&open, profile, false),
        );
        let long_ago = visit(&asleep, profile);
        page::close(&asleep);
        let tomorrow = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0.0, |now| now.as_secs_f64() * 1000.0 + 86_400_000.0);
        let spared = clear("native-other-profile", true, None)
            && clear(profile, false, None)
            && clear("native-private-clear", true, Some(tomorrow));
        run.check(
            "clears of another profile, of site data and of a later time leave a private tab's Back list alone",
            long_ago && spared && wakes(&asleep, profile, true),
        );
        page::end_private_session(profile);
    }

    const RESTORED_GROUPS: &[Group] = groups![
        a_stop_before_a_restored_load_starts_ends_it(base, server),
        a_restored_loads_stop_waits_only_for_its_own_start(base, server),
        reload_loads_a_tab_left_without_a_page(base, server),
        a_tab_opened_again_before_its_history_is_written_keeps_its_back_list(base),
        a_private_tab_keeps_its_back_list_in_memory_until_its_window_closes(base),
        clearing_history_reaches_the_sleeping_and_open_tabs_of_private_windows(base),
    ];

    const LAST_GROUPS: &[Group] = groups![
        the_spelling_panel_is_built_only_when_opened(base),
        a_dead_helper_costs_no_filter(base),
        of_two_edits_in_a_row_the_later_one_counts(base),
        a_list_that_does_not_load_costs_no_filter(base),
        a_note_in_somebodys_filters_compiles_no_list(base),
        helpers_that_keep_dying_leave_the_next_start_free_to_compile(base),
        quitting_while_the_helper_works_counts_as_no_crash(base),
        a_page_left_on_screen_leaves_its_reopened_tab_alone(base),
        a_helper_ends_with_ardia_in_the_middle_of_a_list(base),
        a_quit_waits_for_the_rule_files(base),
        theme_removals_resample_the_page(base),
        an_early_stop_ends_only_the_load_it_was_pressed_for(base, server),
        a_history_step_over_a_running_load_keeps_its_place(base, server),
        a_history_step_ends_a_load_whose_start_ardia_has_not_heard_of(base, server),
        a_history_step_shows_its_page_after_webkit_lost_the_copy_it_kept(base),
        a_lost_history_step_is_not_repeated_after_stop(base),
        after_stop_on_a_lost_step_back_and_forward_count_from_the_page_shown(base),
        a_peek_page_waits_for_its_first_paint_on_ardias_backdrop(base, server),
        site_zoom_follows_live_pages(base),
        site_zoom_and_prompt_cancellation(base),
        webkit_switch_frame_follows_native_visibility(base),
        worker_opener_follows_native_visibility(base),
        pages_and_popups_turn_on_webkits_own_protected_video_decoding(base),
    ];

    const VIDEO_GROUPS: &[Group] = groups![a_blocked_site_plays_only_what_somebody_asks_for(base)];

    const FRAMED_VIDEO_GROUPS: &[Group] = groups![
        a_blocked_site_plays_only_what_somebody_asks_for_in_a_frame(base),
        a_blocked_site_plays_only_what_somebody_asks_for_after_a_failed_source(base),
    ];

    const PAGES_PART: &str = "pages";
    const GROUP_PARTS: &[(&str, &[Group])] = &[
        ("last", LAST_GROUPS),
        ("videos", VIDEO_GROUPS),
        ("framed-videos", FRAMED_VIDEO_GROUPS),
    ];

    fn wanted_part() -> Result<Option<String>, String> {
        let Ok(part) = std::env::var("ARDIA_WEBKIT_NATIVE_PART") else {
            return Ok(None);
        };
        let names: Vec<&str> = std::iter::once(PAGES_PART)
            .chain(GROUP_PARTS.iter().map(|(name, _)| *name))
            .collect();
        if names.contains(&part.as_str()) {
            Ok(Some(part))
        } else {
            Err(format!(
                "FAIL ARDIA_WEBKIT_NATIVE_PART={part:?} is none of {names:?}"
            ))
        }
    }

    fn keep_files_apart(part: &str) -> std::io::Result<crate::common::OwnFolder> {
        let root = std::env::temp_dir().join("ardia-webkit-native-parts");
        let folder = crate::common::own_folder(&root, part)?;
        for name in ["ARDIA_DATA_DIR", "TMPDIR"] {
            unsafe { std::env::set_var(name, folder.path()) };
        }
        Ok(folder)
    }

    fn run_only(wanted: &str, run: &mut Run, base: &str, server: &Server) -> Result<(), String> {
        let groups: Vec<Group> = [
            RESTORED_GROUPS,
            LAST_GROUPS,
            VIDEO_GROUPS,
            FRAMED_VIDEO_GROUPS,
        ]
        .concat();
        let chosen = crate::common::named(&groups, wanted)?;
        run_alone(chosen, run, base, server)
    }

    fn run_alone<'a>(
        chosen: impl IntoIterator<Item = &'a Group>,
        run: &mut Run,
        base: &str,
        server: &Server,
    ) -> Result<(), String> {
        let first = TabId::new("native-only-first");
        let opened = page::open(spec(&first, format!("{base}/strict"), &Seen::default())).is_some();
        let rules_ready = wait(20, || {
            content_rules::state()["ready"].as_bool() == Some(true)
                && content_rules::loads_waiting() == 0
        });
        page::close(&first);
        if !opened || !rules_ready {
            return Err("the content rules never got ready".into());
        }
        for (name, group) in chosen {
            eprintln!("group {name}");
            group(run, base, server);
        }
        Ok(())
    }

    fn report(run: &Run, scratch: &std::path::Path) -> i32 {
        let _ = std::fs::remove_dir_all(scratch);
        eprintln!("{} passed, {} failed", run.passed, run.failures.len());
        i32::from(!run.failures.is_empty())
    }

    pub fn run() -> i32 {
        let part = match wanted_part() {
            Ok(part) => part,
            Err(problem) => {
                eprintln!("{problem}");
                return 2;
            }
        };
        let _own_folder = match keep_files_apart(part.as_deref().unwrap_or("all")) {
            Ok(folder) => folder,
            Err(problem) => {
                eprintln!("no folder of its own for this run: {problem}");
                return 1;
            }
        };
        unsafe {
            let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            let _: bool = msg_send![app, setActivationPolicy: 2isize];
        }
        let Some(server) = serve() else {
            eprintln!("no local server");
            return 1;
        };
        let scratch = scratch_folder();
        let _ = std::fs::remove_dir_all(&scratch);
        let _ = std::fs::create_dir_all(&scratch);
        let resources = rules(&scratch);
        let first_helper_waits = a_helper_dies_after(0);
        content_rules::start(Some(&scratch), Some(resources));
        page::set_history_dir(Some(scratch.join("Chromium")));
        let reported: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
        let report_into = reported.clone();
        let folder = scratch.join("Downloads");
        let _ = std::fs::create_dir_all(&folder);
        let answer_folder = folder.clone();
        downloads::install(
            Arc::new(move |_profile, item| {
                if let Ok(mut items) = report_into.lock() {
                    items.push(item);
                }
            }),
            Arc::new(move |_profile, answer| answer(Some(answer_folder.clone()), false)),
        );

        let mut run = Run {
            failures: Vec::new(),
            passed: 0,
        };
        let base = format!("http://127.0.0.1:{}", server.port);
        let part_groups = GROUP_PARTS
            .iter()
            .find(|(name, _)| part.as_deref() == Some(*name));
        let alone = match (crate::common::only(), part_groups) {
            (Some(wanted), _) => Some(run_only(&wanted, &mut run, &base, &server)),
            (None, Some((_, groups))) => Some(run_alone(*groups, &mut run, &base, &server)),
            (None, None) => None,
        };
        if let Some(ran) = alone {
            if let Err(problem) = ran {
                eprintln!("{problem}");
                let _ = std::fs::remove_dir_all(&scratch);
                return 2;
            }
            return report(&run, &scratch);
        }
        let pause = tell_helpers(HELPERS_WAIT, "");
        let rules_waiting = content_rules::state()["ready"].as_bool() != Some(true);
        let early_seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let early_tab = TabId::new("native-early-close");
        let kept_view: Option<objc2::rc::Retained<AnyObject>> =
            page::open(spec(&early_tab, format!("{base}/early-close"), &early_seen)).and_then(
                |view| unsafe { objc2::rc::Retained::retain(view.0.cast::<AnyObject>()) },
            );
        page::close(&early_tab);
        let restored_seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let restored_closed_tab = TabId::new("native-restored-closed");
        let restored_tab = TabId::new("native-restored-waits");
        save_tab_history(
            &scratch,
            &restored_closed_tab,
            &format!("{base}/restored-closed"),
        );
        save_tab_history(&scratch, &restored_tab, &format!("{base}/restored-waits"));
        let restored_closed_view: Option<objc2::rc::Retained<AnyObject>> = page::open(spec(
            &restored_closed_tab,
            format!("{base}/restored-closed"),
            &restored_seen,
        ))
        .and_then(|view| unsafe { objc2::rc::Retained::retain(view.0.cast::<AnyObject>()) });
        page::close(&restored_closed_tab);
        let restored_view: Option<objc2::rc::Retained<AnyObject>> = page::open(spec(
            &restored_tab,
            format!("{base}/restored-waits"),
            &restored_seen,
        ))
        .and_then(|view| unsafe { objc2::rc::Retained::retain(view.0.cast::<AnyObject>()) });
        let restored_waited = restored_view.as_deref().is_some_and(never_loaded);
        let typed_seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let typed_tab = TabId::new("native-typed-waits");
        let typed_view: Option<objc2::rc::Retained<AnyObject>> =
            page::open(spec(&typed_tab, String::new(), &typed_seen)).and_then(|view| unsafe {
                objc2::rc::Retained::retain(view.0.cast::<AnyObject>())
            });
        page::load(&typed_tab, &format!("{base}/typed-older"));
        page::load(&typed_tab, &format!("{base}/typed-newer"));
        let typed_waited = typed_view.as_deref().is_some_and(never_loaded);
        let typed_closed_tab = TabId::new("native-typed-closed");
        let typed_closed_view: Option<objc2::rc::Retained<AnyObject>> =
            page::open(spec(&typed_closed_tab, String::new(), &typed_seen)).and_then(
                |view| unsafe { objc2::rc::Retained::retain(view.0.cast::<AnyObject>()) },
            );
        page::load(&typed_closed_tab, &format!("{base}/typed-closed"));
        page::close(&typed_closed_tab);
        let started = wait(20, || pause.with_file_name(A_HELPER_WAITS).exists());
        let compiling = content_rules::state();
        let _ = std::fs::remove_file(pause);
        run.check(
            "a cold store stays unready while the first helper is compiling",
            started && compiling["ready"] == false && !compiling["loading"].is_null(),
        );
        let first_load_decided = wait(5, || content_rules::loads_waiting() == 0);
        if rules_waiting {
            run.check(
                "a tab closed before its first load never sends its request",
                first_load_decided
                    && kept_view.as_deref().is_some_and(never_loaded)
                    && !server
                        .requests
                        .lock()
                        .is_ok_and(|r| r.contains("/early-close")),
            );
        } else {
            eprintln!("skip a tab closed before its first load (rules were ready at once)");
        }
        drop(kept_view);
        if rules_waiting {
            run.check(
                "a tab restored with its history waits for the content rules before loading",
                restored_waited,
            );
            run.check(
                "a restored tab closed before its first load never sends its request",
                first_load_decided
                    && restored_closed_view.as_deref().is_some_and(never_loaded)
                    && !requested(&server, "/restored-closed"),
            );
        } else {
            eprintln!(
                "skip restored tabs waiting for the content rules (rules were ready at once)"
            );
        }
        let compiled = wait(20, || content_rules::state()["lists"].as_u64() == Some(1));
        let rules = content_rules::state();
        run.check(
            "the content rules compile in the helper process, not in the app",
            compiled && rules["helperLists"].as_u64() == Some(1) && rules["error"].is_null(),
        );
        let rules_folder = scratch.join(content_rules::FOLDER);
        run.check(
            "after a helper that died, another one compiles, and nothing stays marked unfinished",
            compiled
                && !first_helper_waits.exists()
                && wait(5, || {
                    !rules_folder
                        .join(content_rules::compile_guard::MARKER_FILE)
                        .exists()
                }),
        );
        run.check(
            "a restored tab loads its page once the content rules settle",
            wait(20, || requested(&server, "/restored-waits")),
        );
        page::close(&restored_tab);
        drop(restored_closed_view);
        drop(restored_view);
        if rules_waiting {
            run.check(
                "a typed URL waits for the content rules before loading",
                typed_waited,
            );
            run.check(
                "a tab closed while its typed URL waits never sends it",
                first_load_decided
                    && typed_closed_view.as_deref().is_some_and(never_loaded)
                    && !requested(&server, "/typed-closed"),
            );
        } else {
            eprintln!("skip typed URLs waiting for the content rules (rules were ready at once)");
        }
        run.check(
            "the newest typed URL loads once the content rules settle",
            wait(20, || requested(&server, "/typed-newer")),
        );
        if rules_waiting {
            run.check(
                "a typed URL replaced while waiting for the content rules never goes out",
                !requested(&server, "/typed-older"),
            );
        }
        page::close(&typed_tab);
        drop(typed_closed_view);
        drop(typed_view);
        let seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let tab = TabId::new("native-tab");
        run.check(
            "open returns a page view",
            page::open(spec(&tab, format!("{base}/"), &seen)).is_some(),
        );
        run.check(
            "page loads and reports its title",
            wait(20, titled(&seen, "Native test")),
        );
        run.check(
            "page script reports icons",
            wait(5, || {
                any(
                    &seen,
                    |e| matches!(e, WebKitEvent::Icons(i) if !i.is_empty()),
                )
            }),
        );
        run.check(
            "content rules block the listed image",
            wait(5, || requested(&server, "/allowed.png?for=/"))
                && !requested(&server, "/blocked-by-rules.png?for=/"),
        );
        run.check(
            "a popup without a gesture is blocked",
            wait(5, || {
                any(&seen, |e| {
                    matches!(e, WebKitEvent::Page(PageEvent::PopupBlocked { .. }))
                })
            }),
        );

        let answer: Arc<Mutex<Option<Option<String>>>> = Arc::new(Mutex::new(None));
        let slot = answer.clone();
        page::evaluate(
            &tab,
            "post(\"result\", JSON.stringify(document.querySelectorAll(\"p\").length + 1))",
            Box::new(move |value| {
                if let Ok(mut slot) = slot.lock() {
                    *slot = Some(value);
                }
            }),
        );
        run.check(
            "evaluate returns through callAsyncJavaScript",
            wait(5, || {
                answer
                    .lock()
                    .is_ok_and(|a| a.as_ref().is_some_and(|v| v.as_deref() == Some("2")))
            }),
        );

        let evaluated = |script: &str| -> Option<String> {
            let answer: Arc<Mutex<Option<Option<String>>>> = Arc::new(Mutex::new(None));
            let slot = answer.clone();
            page::evaluate(
                &tab,
                script,
                Box::new(move |value| {
                    if let Ok(mut slot) = slot.lock() {
                        *slot = Some(value);
                    }
                }),
            );
            wait(5, || answer.lock().is_ok_and(|a| a.is_some()));
            answer.lock().ok().and_then(|a| a.clone()).flatten()
        };
        evaluated(
            "getSelection().selectAllChildren(document.querySelector(\"p\")); post(\"result\", \"true\")",
        );
        run.check(
            "the Use Selection for Find script posts the page's selection",
            evaluated(app::site::SELECTION_FOR_FIND_SCRIPT)
                .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                == Some(Value::String("needle one needle two needle three".into())),
        );
        let drawn = evaluated(app::coordinator::PAGE_DRAW_STATE_SCRIPT)
            .and_then(|text| serde_json::from_str::<Value>(&text).ok());
        run.check(
            "the full screen draw probe posts the page's size and full screen state",
            drawn
                .as_ref()
                .and_then(Value::as_array)
                .is_some_and(|list| {
                    list.len() == 3
                        && list[0].as_f64().is_some_and(|w| w > 0.0)
                        && list[1].as_f64().is_some_and(|h| h > 0.0)
                        && list[2] == Value::Bool(false)
                }),
        );

        let lost: Arc<Mutex<Option<Option<Value>>>> = Arc::new(Mutex::new(None));
        let lost_slot = lost.clone();
        services::run(
            &tab,
            Some("a-frame-that-was-let-go"),
            "window.__ardiaS39 = 1; 1",
            Some(Box::new(move |value| {
                if let Ok(mut slot) = lost_slot.lock() {
                    *slot = Some(value);
                }
            })),
        );
        let lost_answer = wait(3, || lost.lock().is_ok_and(|a| a.is_some()))
            .then(|| lost.lock().ok().and_then(|a| a.clone()))
            .flatten();
        let main: Arc<Mutex<Option<Option<Value>>>> = Arc::new(Mutex::new(None));
        let main_slot = main.clone();
        services::run(
            &tab,
            None,
            "typeof window.__ardiaS39",
            Some(Box::new(move |value| {
                if let Ok(mut slot) = main_slot.lock() {
                    *slot = Some(value);
                }
            })),
        );
        let main_answer = wait(3, || main.lock().is_ok_and(|a| a.is_some()))
            .then(|| main.lock().ok().and_then(|a| a.clone()).flatten())
            .flatten();
        run.check(
            "a command for a frame Ardia let go of never runs in the main frame",
            lost_answer == Some(None) && main_answer == Some(Value::String("undefined".into())),
        );

        let run_js = |code: &str| -> Option<Value> {
            let slot: Arc<Mutex<Option<Option<Value>>>> = Arc::new(Mutex::new(None));
            let answer = slot.clone();
            services::run(
                &tab,
                None,
                code,
                Some(Box::new(move |value| {
                    if let Ok(mut guard) = answer.lock() {
                        *guard = Some(value);
                    }
                })),
            );
            wait(3, || slot.lock().is_ok_and(|a| a.is_some()))
                .then(|| slot.lock().ok().and_then(|a| a.clone()).flatten())
                .flatten()
        };
        let bool_true = run_js("true");
        let bool_false = run_js("false");
        let num_42 = run_js("42");
        run.check(
            "services::run preserves JS booleans as JSON booleans and numbers as numbers",
            bool_true == Some(Value::Bool(true))
                && bool_false == Some(Value::Bool(false))
                && num_42.as_ref().and_then(Value::as_f64) == Some(42.0),
        );

        {
            use objc2::MainThreadMarker;
            use objc2::rc::{Allocated, Retained};
            use objc2_foundation::{NSPoint, NSRect, NSSize};

            let pip_seen: Seen = Arc::new(Mutex::new(Vec::new()));
            let pip_tab = TabId::new("native-pip-return");
            let opened = page::open(spec(&pip_tab, "about:blank".into(), &pip_seen));
            let passed = MainThreadMarker::new()
                .zip(opened)
                .is_some_and(|_pair| unsafe {
                    let handle = opened.expect("opened");
                    let web = handle.0.cast::<AnyObject>();
                    let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(400.0, 300.0));
                    let win_alloc: *mut AnyObject = msg_send![class!(NSWindow), alloc];
                    let win: *mut AnyObject = msg_send![
                        win_alloc,
                        initWithContentRect: frame,
                        styleMask: 1usize | 2 | 4 | 8,
                        backing: 2usize,
                        defer: false
                    ];
                    let _: () = msg_send![win, setReleasedWhenClosed: false];
                    let _: () = msg_send![win, setAlphaValue: 0.0f64];
                    let container_class = fake_native_view_container_class();
                    let container_alloc: Allocated<AnyObject> = msg_send![container_class, alloc];
                    let container: Retained<AnyObject> =
                        msg_send![container_alloc, initWithFrame: frame];
                    let _: () = msg_send![&*container, setHidden: true];
                    let _: () = msg_send![&*container, addSubview: web];
                    let content: *mut AnyObject = msg_send![win, contentView];
                    let _: () = msg_send![content, addSubview: &*container];
                    let hidden_before: bool = msg_send![web, isHiddenOrHasHiddenAncestor];
                    let delegate: *mut AnyObject = msg_send![web, UIDelegate];
                    let _: () = msg_send![delegate, _webViewFullscreenMayReturnToInline: web];
                    let hidden_after: bool = msg_send![web, isHiddenOrHasHiddenAncestor];
                    let container_hidden_after: bool = msg_send![&*container, isHidden];
                    let _: () = msg_send![&*container, setHidden: true];
                    let _: () = msg_send![web, setHidden: true];
                    let held_retiring = page::hold_retiring(&pip_tab).is_some();
                    let _: () = msg_send![delegate, _webViewFullscreenMayReturnToInline: web];
                    let held_container_stays_hidden: bool = msg_send![&*container, isHidden];
                    let held_web_stays_hidden: bool = msg_send![web, isHidden];
                    let _: () = msg_send![web, removeFromSuperview];
                    let _: () = msg_send![win, close];
                    let _: () = msg_send![win, release];
                    hidden_before
                        && !hidden_after
                        && !container_hidden_after
                        && held_retiring
                        && held_container_stays_hidden
                        && held_web_stays_hidden
                });
            let activate_count = if wait(3, || {
                any(&pip_seen, |e| {
                    matches!(e, WebKitEvent::ActivateForPictureInPicture { .. })
                })
            }) {
                pip_seen
                    .lock()
                    .unwrap()
                    .iter()
                    .filter(|(_, e)| matches!(e, WebKitEvent::ActivateForPictureInPicture { .. }))
                    .count()
            } else {
                0
            };
            page::release_retiring(&pip_tab);
            run.check(
                "Picture in Picture return-to-inline unhides active tabs synchronously and ignores held retiring tabs",
                passed && activate_count == 1,
            );
        }

        page::find(&tab, "needle", true);
        run.check(
            "find counts matches",
            wait(5, || {
                any(&seen, |e| matches!(e, WebKitEvent::FindMatches(Some(3), _)))
            }),
        );
        let before_find = seen.lock().map(|events| events.len()).unwrap_or(0);
        page::find(&tab, "needle", false);
        run.check(
            "reverse find reports a fresh result",
            wait(5, || {
                seen.lock().is_ok_and(|events| {
                    events
                        .iter()
                        .skip(before_find)
                        .any(|(_, event)| matches!(event, WebKitEvent::FindMatches(Some(3), _)))
                })
            }),
        );
        page::stop_finding(&tab);

        page::zoom_step(&tab, 1);
        run.check(
            "zoom step reports the new zoom",
            wait(3, || {
                any(
                    &seen,
                    |e| matches!(e, WebKitEvent::Zoom(z) if (*z - 1.1).abs() < 0.01),
                )
            }),
        );
        page::set_zoom(&tab, 1.0);

        let site_seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let site_tab = TabId::new("native-default-zoom-site");
        let blank_seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let blank_tab = TabId::new("native-default-zoom-blank");
        let both_open = page::open(spec(&site_tab, format!("{base}/"), &site_seen)).is_some()
            && page::open(spec(&blank_tab, "about:blank".into(), &blank_seen)).is_some();
        let site_loaded = both_open && wait(20, titled(&site_seen, "Native test"));
        let rendering = |tab: &TabId, zoom: f64| {
            page::web_of(tab).is_some_and(|web| (unsafe { web.pageZoom() } - zoom).abs() < 0.001)
        };
        let reported_default = |seen: &Seen| {
            any(
                seen,
                |event| matches!(event, WebKitEvent::Zoom(z) if (*z - 1.25).abs() < 0.001),
            )
        };
        page::set_zoom(&tab, 1.5);
        run.check(
            "a site's new zoom reaches its other tab before the default changes",
            site_loaded && rendering(&site_tab, 1.5) && rendering(&tab, 1.5),
        );
        page::set_default_zoom(1.25);
        run.check(
            "a page on a site with a saved zoom neither adopts nor reports the new default",
            rendering(&site_tab, 1.5) && !reported_default(&site_seen),
        );
        run.check(
            "a page without a host follows and reports the new default",
            rendering(&blank_tab, 1.25) && reported_default(&blank_seen),
        );
        run.check(
            "a page at its own zoom neither adopts nor reports the new default",
            rendering(&tab, 1.5) && !reported_default(&seen),
        );
        let fresh_tab = TabId::new("native-default-zoom-fresh");
        let fresh_seen: Seen = Arc::default();
        run.check(
            "a new tab on the same site still opens at its saved zoom",
            page::open(spec(&fresh_tab, format!("{base}/"), &fresh_seen)).is_some()
                && rendering(&fresh_tab, 1.5),
        );
        page::close(&fresh_tab);
        page::set_zoom(&tab, 1.25);
        page::set_default_zoom(1.0);
        run.check(
            "both pages on a site back at the default zoom follow the next default",
            rendering(&site_tab, 1.0) && rendering(&tab, 1.0),
        );
        page::set_zoom(&tab, 1.0);
        page::close(&site_tab);
        page::close(&blank_tab);

        page::set_muted(&tab, true);
        page::set_muted(&tab, false);
        page::set_visible(&tab, false);
        page::set_visible(&tab, true);
        page::focus(&tab);

        page::load(&tab, &format!("{base}/picker"));
        if wait(10, titled(&seen, "picker")) {
            picked_rules_find_only_the_picked_element(&mut run, &tab);
        } else {
            run.check("the picker page loads", false);
        }

        page::load(&tab, &format!("{base}/hsts"));
        run.check(
            "a page with an HSTS header loads",
            wait(10, titled(&seen, "hsts")),
        );

        page::load(&tab, &format!("{base}/dialogs"));
        run.check(
            "dialogs from a page outside any window are answered at once",
            wait(10, titled(&seen, "dialogs")),
        );

        long_prompts_stay_on_one_scrolling_line(&mut run, &tab, &base, &seen);

        page::load(&tab, &format!("{base}/upload"));
        if wait(10, titled(&seen, "upload")) {
            uploads_reach_the_page(&mut run, &tab, &scratch, &base, &seen, &server);
            a_stop_while_a_redirect_changes_process_ends_the_load(
                &mut run, &tab, &base, &seen, &server,
            );
        } else {
            run.check("the upload page loads", false);
        }

        page::load(&tab, &format!("{base}/download"));
        run.check(
            "an attachment becomes a finished download",
            wait(15, || {
                reported
                    .lock()
                    .is_ok_and(|items| items.iter().any(|i| i.to_string().contains("\"finished\"")))
            }),
        );
        run.check(
            "the download lands in the chosen folder",
            folder.join("native.txt").is_file(),
        );

        let unreachable = closed_port_url();
        if let Some(unreachable) = &unreachable {
            page::load(&tab, unreachable);
        }
        run.check(
            "an unreachable host shows the error page",
            unreachable.as_deref().is_some_and(|unreachable| {
                wait(15, || {
                    any(&seen, |e| {
                        matches!(e, WebKitEvent::Navigation(n) if n.url.starts_with(unreachable) && !n.loading && !n.title.is_empty())
                    })
                })
            }),
        );

        page::load(&tab, "http://127.0.0.1:1/");
        let restricted_shown = wait(15, || {
            any(
                &seen,
                |e| matches!(e, WebKitEvent::Navigation(n) if n.url == "http://127.0.0.1:1/" && !n.loading && !n.title.is_empty()),
            )
        });
        run.check(
            "a restricted port shows the ERR_UNSAFE_PORT error page",
            restricted_shown
                && evaluated_on(
                    &tab,
                    r#"post("result", JSON.stringify(document.body.textContent.includes("ERR_UNSAFE_PORT")))"#,
                )
                .as_deref()
                    == Some("true"),
        );

        let before_media = seen.lock().map(|e| e.len()).unwrap_or(0);
        page::load(&tab, &format!("{base}/media"));
        let media_ready = wait(10, titled(&seen, "media"));
        let call_actions = serde_json::json!(["togglemicrophone", "togglecamera", "hangup"]);
        services::run(
            &tab,
            None,
            r#"navigator.mediaSession.playbackState = "playing";
const audio = document.querySelector("audio");
audio.dispatchEvent(new Event("play", { bubbles: true }));
document.dispatchEvent(new CustomEvent("ardia:media-session", {
  detail: JSON.stringify({ actions: ["togglemicrophone", "togglecamera", "hangup", "unsupported"] }),
}));
true"#,
            None,
        );
        run.check(
            "the WebKit media reporter forwards only known call actions",
            media_ready
                && wait(5, || {
                    any(&seen, |e| {
                        matches!(e, WebKitEvent::Message(m)
                        if m.kind == "nowPlaying" && m.data.get("actions") == Some(&call_actions))
                    })
                }),
        );

        let seen_since = |before: usize, test: &dyn Fn(&WebKitEvent) -> bool| {
            seen.lock()
                .is_ok_and(|events| events.iter().skip(before).any(|(_, e)| test(e)))
        };
        let main_frame_media_since = |before: usize, previous: Option<&str>| {
            seen.lock().ok().and_then(|events| {
                events.iter().skip(before).find_map(|(_, e)| match e {
                    WebKitEvent::Message(m)
                        if m.kind == "media"
                            && m.main_frame
                            && Some(m.frame.as_str()) != previous =>
                    {
                        Some(m.frame.clone())
                    }
                    _ => None,
                })
            })
        };
        let mut previous_frame = None;
        let first_media_reported = wait(5, || {
            previous_frame = main_frame_media_since(before_media, None);
            previous_frame.is_some()
        });
        let mut every_load_reset_its_frames = first_media_reported;
        for path in ["/media?reload", "/media", "/media?reload"] {
            let before = seen.lock().map(|e| e.len()).unwrap_or(0);
            page::load(&tab, &format!("{base}{path}"));
            let committed = wait(10, || {
                seen_since(
                    before,
                    &|e: &WebKitEvent| matches!(e, WebKitEvent::Navigation(n) if n.url.ends_with(path) && n.title == "media" && !n.loading),
                )
            });
            services::run(
                &tab,
                None,
                "document.querySelector(\"audio\").dispatchEvent(new Event(\"play\")); true",
                None,
            );
            let fresh_frame = committed
                && wait(5, || {
                    main_frame_media_since(before, previous_frame.as_deref()).is_some()
                });
            let reset = fresh_frame && services::frame_count(&tab) == 1;
            if !reset {
                eprintln!(
                    "frame reset at {path}: committed {committed}, fresh frame {fresh_frame}, records {}",
                    services::frame_count(&tab)
                );
            }
            every_load_reset_its_frames &= reset;
            previous_frame = main_frame_media_since(before, previous_frame.as_deref());
        }
        run.check(
            "frame records reset when a page commits",
            every_load_reset_its_frames,
        );

        let before_again = seen.lock().map(|e| e.len()).unwrap_or(0);
        page::load(&tab, &format!("{base}/again"));
        let again_loaded = wait(10, || {
            seen_since(
                before_again,
                &|e: &WebKitEvent| matches!(e, WebKitEvent::Navigation(n) if n.url.ends_with("/again") && !n.loading),
            )
        });
        let navigate = |command: fn(&TabId)| {
            let before = page::document_count(&tab);
            command(&tab);
            wait(10, || {
                page::document_count(&tab) > before && !services::page_loading(&tab)
            })
        };
        run.check("back finishes", navigate(page::go_back));
        run.check("forward finishes", navigate(page::go_forward));
        run.check("reload finishes", navigate(|tab| page::reload(tab, false)));
        run.check(
            "reload from origin finishes",
            navigate(|tab| page::reload(tab, true)),
        );
        page::stop(&tab);

        page::flush_history();
        let retired_generation = page::generation(&tab);
        page::close(&tab);
        let command_rejected = std::rc::Rc::new(std::cell::Cell::new(false));
        let reply = command_rejected.clone();
        services::run(
            &tab,
            None,
            "document.querySelector('audio')?.pause(); true",
            Some(Box::new(move |value| reply.set(value.is_none()))),
        );
        run.check(
            "close retires the native media page and its command target",
            retired_generation.is_some()
                && !page::has(&tab)
                && page::generation(&tab).is_none()
                && command_rejected.get(),
        );
        let history = scratch.join("Chromium").join("WebKit Tab History");
        run.check(
            "history is saved on close",
            wait(5, || {
                std::fs::read_dir(&history)
                    .map(|dirs| {
                        dirs.flatten().any(|d| {
                            std::fs::read_dir(d.path()).is_ok_and(|mut f| f.next().is_some())
                        })
                    })
                    .unwrap_or(false)
            }),
        );
        let restored: Seen = Arc::new(Mutex::new(Vec::new()));
        run.check(
            "reopening restores the page",
            again_loaded
                && page::open(spec(&tab, format!("{base}/again"), &restored)).is_some()
                && wait(15, || {
                    any(
                        &restored,
                        |e| matches!(e, WebKitEvent::Navigation(n) if n.can_go_back),
                    )
                }),
        );
        run.check(
            "reopening a retired WebKit page uses a fresh generation",
            page::generation(&tab)
                .zip(retired_generation)
                .is_some_and(|(current, retired)| current != retired),
        );
        page::close(&tab);
        for (_, group) in RESTORED_GROUPS {
            group(&mut run, &base, &server);
        }

        let source = TabId::new("native-copy-source");
        let source_seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let landed = |seen: &Seen, path: &str, back: bool, forward: bool| {
            let path = path.to_owned();
            any(seen, move |e| {
                matches!(e, WebKitEvent::Navigation(n)
                    if n.url.ends_with(&path) && !n.loading
                        && n.can_go_back == back && n.can_go_forward == forward)
            })
        };
        let mut in_the_middle = page::open(spec(&source, format!("{base}/"), &source_seen))
            .is_some()
            && wait(10, || landed(&source_seen, "/", false, false));
        page::load(&source, &format!("{base}/again"));
        in_the_middle &= wait(10, || landed(&source_seen, "/again", true, false));
        page::load(&source, &format!("{base}/third"));
        in_the_middle &= wait(10, || landed(&source_seen, "/third", true, false));
        page::go_back(&source);
        in_the_middle &= wait(10, || landed(&source_seen, "/again", true, true));
        let opens_in_the_middle = |copy: &TabId| {
            let copied: Seen = Arc::new(Mutex::new(Vec::new()));
            page::copy_history(copy, &source, "native-test");
            let opened = page::open(spec(copy, format!("{base}/again"), &copied)).is_some()
                && wait(15, || landed(&copied, "/again", true, true));
            page::close(copy);
            opened
        };
        let source_file = history
            .join(format!(
                "p{}",
                app::webkit::page_text::hex_upper("native-test")
            ))
            .join(app::webkit::page_text::hex_upper(source.as_str()));
        let _ = std::fs::remove_file(&source_file);
        let only_live = !source_file.exists();
        run.check(
            "a copy of an open page starts with its back and forward history",
            in_the_middle && only_live && opens_in_the_middle(&TabId::new("native-copy-of-open")),
        );
        page::flush_history();
        page::close(&source);
        run.check(
            "a copy of a closed page starts with its saved back and forward history",
            in_the_middle && opens_in_the_middle(&TabId::new("native-copy-of-closed")),
        );
        let moved_on = TabId::new("native-copy-moved-on");
        let moved_seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let elsewhere = page::open(spec(&moved_on, format!("{base}/third"), &moved_seen)).is_some()
            && wait(10, || landed(&moved_seen, "/third", false, false));
        page::copy_history(&source, &moved_on, "native-test");
        let own_seen: Seen = Arc::new(Mutex::new(Vec::new()));
        run.check(
            "a copy of a page that moved on gives way to the tab's own saved history",
            in_the_middle
                && elsewhere
                && page::open(spec(&source, format!("{base}/again"), &own_seen)).is_some()
                && wait(15, || landed(&own_seen, "/again", true, true)),
        );
        page::close(&source);
        page::close(&moved_on);

        let origin = format!("http://127.0.0.1:{}", server.port);
        let cookie_seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let cookie_tab = TabId::new("native-cookie");
        let cookie_loaded = page::open(spec(&cookie_tab, format!("{base}/cookie"), &cookie_seen))
            .is_some()
            && wait(10, titled(&cookie_seen, "cookie"));
        let set = cookie_of(&cookie_tab);
        page::flush_history();
        let tab_history = history
            .join(format!(
                "p{}",
                app::webkit::page_text::hex_upper("native-test")
            ))
            .join(app::webkit::page_text::hex_upper("native-cookie"));
        let saved = wait(5, || tab_history.is_file());
        let cleared = Arc::new(Mutex::new(false));
        let flag = cleared.clone();
        page::clear_browsing_data(
            "native-test",
            true,
            true,
            true,
            None,
            Box::new(move |_| {
                if let Ok(mut done) = flag.lock() {
                    *done = true;
                }
            }),
        );
        let finished = wait(10, || cleared.lock().is_ok_and(|d| *d));
        run.check(
            "clearing browsing data removes WebKit cookies",
            cookie_loaded
                && set.as_deref() == Some("\"native=1\"")
                && finished
                && cookie_of(&cookie_tab).as_deref() == Some("\"\""),
        );
        run.check(
            "a site data write caught by a clear never lands",
            a_clear_cancels_a_carry_write_in_flight(&origin, &cookie_tab),
        );
        run.check(
            "a site data write whose move went stale never lands",
            a_carry_write_whose_move_went_stale_never_lands(),
        );
        run.check(
            "a storage write whose move went stale while its reader loaded never runs",
            a_storage_write_whose_move_went_stale_while_loading_never_runs(&origin),
        );
        page::flush_history();
        let cleared_history = wait(5, || !tab_history.exists());
        page::close(&cookie_tab);
        pump(Duration::from_millis(300));
        run.check(
            "clearing history drops saved tab history and stops pages saved before it",
            saved && cleared_history && !tab_history.exists(),
        );

        site_settings::remember_policy(
            "native-test",
            &origin,
            &serde_json::json!({ "cookies": { "value": "block" } }),
        );
        let blocked_seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let blocked_tab = TabId::new("native-cookie-blocked");
        let blocked_loaded =
            page::open(spec(&blocked_tab, format!("{base}/cookie"), &blocked_seen)).is_some()
                && wait(10, titled(&blocked_seen, "cookie"));
        run.check(
            "a site with cookies blocked gets none on its first load",
            blocked_loaded && cookie_of(&blocked_tab).as_deref() == Some("\"\""),
        );
        page::close(&blocked_tab);

        app::webkit::site_answers::note("native-test", &origin, "popups", Some(true));
        let opener_cookie_seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let opener_cookie_tab = TabId::new("native-cookie-opener");
        let _ = page::open(spec(
            &opener_cookie_tab,
            format!("{base}/cookie-popper"),
            &opener_cookie_seen,
        ));
        let offered = wait(10, || held_offer(&opener_cookie_seen).is_some());
        let allowed_seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let allowed_tab = TabId::new("native-cookie-allowed-popup");
        let allowed_loaded = held_offer(&opener_cookie_seen)
            .and_then(|held| {
                page::adopt_held(
                    &held,
                    spec(
                        &allowed_tab,
                        format!("http://localhost:{}/allowed-popup", server.port),
                        &allowed_seen,
                    ),
                )
            })
            .is_some()
            && wait(10, titled(&allowed_seen, "popup"));
        let answer: Arc<Mutex<Option<Option<String>>>> = Arc::new(Mutex::new(None));
        let slot = answer.clone();
        page::evaluate(
            &opener_cookie_tab,
            "fetch(\"/cookie\").then(() => post(\"result\", JSON.stringify(document.cookie)))",
            Box::new(move |value| {
                if let Ok(mut slot) = slot.lock() {
                    *slot = Some(value);
                }
            }),
        );
        let fetched = wait(5, || answer.lock().is_ok_and(|a| a.is_some()))
            .then(|| answer.lock().ok().and_then(|a| a.clone()).flatten())
            .flatten();
        run.check(
            "an allowed popup leaves its opener's cookie block in place",
            offered && allowed_loaded && fetched.as_deref() == Some("\"\""),
        );
        page::close(&allowed_tab);
        page::close(&opener_cookie_tab);
        app::webkit::site_answers::note("native-test", &origin, "popups", None);
        site_settings::remember_policy("native-test", &origin, &serde_json::json!({}));

        match a_page_at_a_closed_pages_address_still_gets_the_clipboard_guard() {
            Some(ok) => run.check(
                "a page at a closed page's address still gets the clipboard guard",
                ok,
            ),
            None => eprintln!("skip the clipboard guard at a reused address (no address reuse)"),
        }
        run.check(
            "turning the clipboard guard off keeps the page's other scripts",
            turning_the_clipboard_guard_off_keeps_the_pages_other_scripts() == Some(true),
        );

        content_rules::user_filters_text("||localhost^".into());
        let strict_rules_ready = wait(5, || {
            content_rules::strict_blocks("http://localhost/", None, "native-test")
        });
        let strict_seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let strict_tab = TabId::new("native-strict");
        let strict_url = format!("http://localhost:{}/strict", server.port);
        let _ = page::open(spec(&strict_tab, strict_url.clone(), &strict_seen));
        run.check(
            "a strictly blocked page shows the Page blocked interstitial",
            strict_rules_ready && wait(10, titled(&strict_seen, "Page blocked")),
        );
        page::evaluate(
            &strict_tab,
            "document.getElementById(\"proceed\").click(); post(\"result\", \"1\")",
            Box::new(|_| {}),
        );
        run.check(
            "Proceed on the strict interstitial passes the site",
            wait(10, || {
                !content_rules::strict_blocks(&strict_url, None, "native-test")
            }),
        );
        page::close(&strict_tab);
        content_rules::user_filters_text(String::new());

        app::webkit::site_answers::note("native-test", &origin, "popups", Some(true));
        let popper_seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let popper_tab = TabId::new("native-popper");
        let _ = page::open(spec(&popper_tab, format!("{base}/popper"), &popper_seen));
        let offered = wait(10, || held_offer(&popper_seen).is_some());
        pump(Duration::from_millis(800));
        let early = server.requests.lock().is_ok_and(|r| r.contains("/popup"));
        let popup_seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let popup_tab = TabId::new("native-popup");
        let adopted = held_offer(&popper_seen)
            .and_then(|held| {
                page::adopt_held(
                    &held,
                    spec(&popup_tab, format!("{base}/popup"), &popup_seen),
                )
            })
            .is_some();
        run.check(
            "a popup waits for its tab before it navigates",
            offered && !early && adopted && wait(10, titled(&popup_seen, "popup")),
        );
        page::close(&popup_tab);
        page::close(&popper_tab);

        let opener_seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let opener_tab = TabId::new("native-opener");
        let _ = page::open(spec(&opener_tab, format!("{base}/opener"), &opener_seen));
        let offer = wait(10, || held_offer(&opener_seen).is_some())
            .then(|| held_offer(&opener_seen))
            .flatten();
        run.check(
            "a popup closed before it has a tab is revoked",
            offer.as_deref().is_some_and(|held| {
                wait(5, || page::held_count() == 0) && page::closed_before_adoption(held)
            }),
        );
        page::close(&opener_tab);
        app::webkit::site_answers::note("native-test", &origin, "popups", None);

        run.check(
            "site answers are kept under the profile and origin that were asked, not the page's live ones",
            answers_stay_with_the_asked_origin(&base, &origin),
        );

        {
            use objc2::MainThreadMarker;
            use objc2::rc::{Allocated, Retained};
            use objc2_foundation::{NSPoint, NSRect, NSSize};

            define_class!(
                #[unsafe(super(NSView))]
                #[thread_kind = MainThreadOnly]
                #[name = "VKCImageSubjectHighlightView"]
                struct FakeSubjectHighlightView;

                unsafe impl NSObjectProtocol for FakeSubjectHighlightView {}
            );

            let hit_seen: Seen = Arc::new(Mutex::new(Vec::new()));
            let hit_tab = TabId::new("native-hit-overlay");
            let opened = page::open(spec(&hit_tab, "about:blank".into(), &hit_seen));
            let passed = MainThreadMarker::new()
                .zip(opened)
                .is_some_and(|(mtm, handle)| unsafe {
                    let web = handle.0.cast::<AnyObject>();
                    let class_name = (*web).class().name().to_string_lossy().into_owned();
                    let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(800.0, 600.0));
                    let overlay_class = AnyClass::get(c"VKCImageSubjectHighlightView")
                        .unwrap_or_else(FakeSubjectHighlightView::class);
                    let overlay_alloc: Allocated<AnyObject> = msg_send![overlay_class, alloc];
                    let overlay: Retained<AnyObject> =
                        msg_send![overlay_alloc, initWithFrame: frame];
                    let _: () = msg_send![web, addSubview: &*overlay];
                    let hit_overlay: *mut AnyObject =
                        msg_send![web, hitTest: NSPoint::new(400.0, 300.0)];
                    let button = NSView::initWithFrame(NSView::alloc(mtm), frame);
                    let _: () = msg_send![web, addSubview: &*button];
                    let hit_button: *mut AnyObject =
                        msg_send![web, hitTest: NSPoint::new(400.0, 300.0)];
                    class_name.contains("WKWebView")
                        && hit_overlay == web
                        && hit_button == Retained::as_ptr(&button).cast::<AnyObject>().cast_mut()
                });
            let app_windows = || -> usize {
                unsafe {
                    let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
                    if app.is_null() {
                        return 0;
                    }
                    let list: *mut AnyObject = msg_send![app, windows];
                    if list.is_null() {
                        return 0;
                    }
                    msg_send![list, count]
                }
            };
            let windows_before = app_windows();
            let held = page::is_held_in_fullscreen(&hit_tab);
            let exited = page::exit_fullscreen(&hit_tab);
            let focused = page::focus_fullscreen_window(&hit_tab, None, None);
            let waited = page::when_fullscreen_exits(&hit_tab, || {});
            let windows_after = app_windows();
            page::close(&hit_tab);
            run.check(
                "paused video subject overlay passes clicks through to WKWebView while other subviews keep hit testing",
                passed,
            );
            run.check(
                "fullscreen queries on a non-fullscreen WKWebView return false without allocating a window",
                !held && !exited && !focused && !waited && windows_before == windows_after,
            );

            use engine::NativeViewHandle;
            use objc2_app_kit::NSWindow;
            use objc2_web_kit::{WKWebView, WKWebViewConfiguration};
            use std::sync::atomic::{AtomicIsize, Ordering};

            static FAKE_FS_STATE: AtomicIsize = AtomicIsize::new(1);

            define_class!(
                #[unsafe(super(WKWebView, NSView))]
                #[thread_kind = MainThreadOnly]
                #[name = "FakeFullscreenStateWebView"]
                struct FakeFullscreenStateWebView;

                unsafe impl NSObjectProtocol for FakeFullscreenStateWebView {}

                impl FakeFullscreenStateWebView {
                    #[unsafe(method(fullscreenState))]
                    fn fullscreen_state(&self) -> isize {
                        FAKE_FS_STATE.load(Ordering::Relaxed)
                    }
                }
            );

            define_class!(
                #[unsafe(super(NSWindow))]
                #[thread_kind = MainThreadOnly]
                #[name = "FakeWebCoreFullScreenWindow"]
                struct FakeWebCoreFullScreenWindow;

                unsafe impl NSObjectProtocol for FakeWebCoreFullScreenWindow {}
            );

            let active_fs_checked = MainThreadMarker::new().is_some_and(|mtm| unsafe {
                let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(400.0, 300.0));
                let config = WKWebViewConfiguration::new(mtm);
                let web_alloc: Allocated<AnyObject> =
                    msg_send![FakeFullscreenStateWebView::class(), alloc];
                let web: Retained<AnyObject> = msg_send![
                    web_alloc,
                    initWithFrame: frame,
                    configuration: &*config
                ];
                let web_handle =
                    NativeViewHandle(Retained::as_ptr(&web).cast::<std::ffi::c_void>().cast_mut());

                FAKE_FS_STATE.store(1, Ordering::Relaxed);
                let before_detached = app_windows();
                let detached_held = page::view_has_fullscreen_window(web_handle);
                let after_detached = app_windows();

                let normal_alloc: *mut AnyObject = msg_send![class!(NSWindow), alloc];
                let normal_win: *mut AnyObject = msg_send![
                    normal_alloc,
                    initWithContentRect: frame,
                    styleMask: 1usize | 2 | 4 | 8,
                    backing: 2usize,
                    defer: false
                ];
                let _: () = msg_send![normal_win, setReleasedWhenClosed: false];
                let _: () = msg_send![normal_win, setAlphaValue: 0.0f64];
                let container_class = fake_native_view_container_class();
                let container_alloc: Allocated<AnyObject> = msg_send![container_class, alloc];
                let container: Retained<AnyObject> =
                    msg_send![container_alloc, initWithFrame: frame];
                let _: () = msg_send![&*container, addSubview: &*web];
                let normal_content: *mut AnyObject = msg_send![normal_win, contentView];
                let _: () = msg_send![normal_content, addSubview: &*container];
                let before_inline = app_windows();
                let inline_held = page::view_has_fullscreen_window(web_handle);
                let after_inline = app_windows();
                let _: () = msg_send![&*web, removeFromSuperview];
                let _: () = msg_send![normal_win, close];
                let _: () = msg_send![normal_win, release];

                FAKE_FS_STATE.store(2, Ordering::Relaxed);
                let fs_alloc: *mut AnyObject =
                    msg_send![FakeWebCoreFullScreenWindow::class(), alloc];
                let fs_win: *mut AnyObject = msg_send![
                    fs_alloc,
                    initWithContentRect: frame,
                    styleMask: 1usize | 2 | 4 | 8,
                    backing: 2usize,
                    defer: false
                ];
                let _: () = msg_send![fs_win, setReleasedWhenClosed: false];
                let _: () = msg_send![fs_win, setAlphaValue: 0.0f64];
                let fs_content: *mut AnyObject = msg_send![fs_win, contentView];
                let _: () = msg_send![fs_content, addSubview: &*web];
                let before_fs = app_windows();
                let fs_held = page::view_has_fullscreen_window(web_handle);
                let after_fs = app_windows();
                let _: () = msg_send![&*web, removeFromSuperview];
                let _: () = msg_send![fs_win, close];
                let _: () = msg_send![fs_win, release];

                !detached_held
                    && before_detached == after_detached
                    && !inline_held
                    && before_inline == after_inline
                    && fs_held
                    && before_fs == after_fs
            });
            run.check(
                "fullscreen_window_of with non-zero fullscreenState never allocates a window and only matches a fullscreen window",
                active_fs_checked,
            );

            let esc_seen: Seen = Arc::new(Mutex::new(Vec::new()));
            let esc_tab = TabId::new("esc-native");
            let esc_handle = page::open(spec(&esc_tab, format!("{base}/"), &esc_seen));
            let esc_loaded = wait(5, || {
                any(
                    &esc_seen,
                    |e| matches!(e, WebKitEvent::Navigation(n) if !n.loading && n.title == "Native test"),
                )
            });
            let (plain_emitted, shift_ignored, cmd_dot_ignored) = if let Some(handle) = esc_handle {
                let web = handle.0.cast::<AnyObject>();
                unsafe {
                    let esc_chars = objc2_foundation::NSString::from_str("\u{1b}");
                    let shift_ev: Retained<AnyObject> = msg_send![
                        class!(NSEvent),
                        keyEventWithType: objc2_app_kit::NSEventType::KeyDown,
                        location: NSPoint::new(0.0, 0.0),
                        modifierFlags: objc2_app_kit::NSEventModifierFlags::Shift,
                        timestamp: 0.0f64,
                        windowNumber: 0isize,
                        context: std::ptr::null::<AnyObject>(),
                        characters: &*esc_chars,
                        charactersIgnoringModifiers: &*esc_chars,
                        isARepeat: false,
                        keyCode: 53u16
                    ];
                    let _: () = msg_send![web, keyDown: &*shift_ev];
                    let _: () = msg_send![web, cancelOperation: std::ptr::null::<AnyObject>()];
                    let after_shift = any(&esc_seen, |e| matches!(e, WebKitEvent::UnclaimedEscape));

                    let dot = objc2_foundation::NSString::from_str(".");
                    let cmd_dot: Retained<AnyObject> = msg_send![
                        class!(NSEvent),
                        keyEventWithType: objc2_app_kit::NSEventType::KeyDown,
                        location: NSPoint::new(0.0, 0.0),
                        modifierFlags: objc2_app_kit::NSEventModifierFlags::Command,
                        timestamp: 0.0f64,
                        windowNumber: 0isize,
                        context: std::ptr::null::<AnyObject>(),
                        characters: &*dot,
                        charactersIgnoringModifiers: &*dot,
                        isARepeat: false,
                        keyCode: 47u16
                    ];
                    let _: objc2::runtime::Bool = msg_send![web, performKeyEquivalent: &*cmd_dot];
                    let _: () = msg_send![web, cancelOperation: std::ptr::null::<AnyObject>()];
                    let after_cmd_dot =
                        any(&esc_seen, |e| matches!(e, WebKitEvent::UnclaimedEscape));

                    let plain_ev: Retained<AnyObject> = msg_send![
                        class!(NSEvent),
                        keyEventWithType: objc2_app_kit::NSEventType::KeyDown,
                        location: NSPoint::new(0.0, 0.0),
                        modifierFlags: objc2_app_kit::NSEventModifierFlags::empty(),
                        timestamp: 0.0f64,
                        windowNumber: 0isize,
                        context: std::ptr::null::<AnyObject>(),
                        characters: &*esc_chars,
                        charactersIgnoringModifiers: &*esc_chars,
                        isARepeat: false,
                        keyCode: 53u16
                    ];
                    let _: () = msg_send![web, keyDown: &*plain_ev];
                    let _: () = msg_send![web, cancelOperation: std::ptr::null::<AnyObject>()];
                    let after_plain = any(&esc_seen, |e| matches!(e, WebKitEvent::UnclaimedEscape));
                    (after_plain, !after_shift, !after_cmd_dot)
                }
            } else {
                (false, false, false)
            };
            page::close(&esc_tab);
            run.check(
                "ArdiaWKWebView emits UnclaimedEscape only for unmodified Escape, not Shift+Escape or Cmd+.",
                esc_loaded && plain_emitted && shift_ignored && cmd_dot_ignored,
            );
            run.check(
                "ArdiaWKWebView reports a key in the page as the person's own input",
                esc_loaded && any(&esc_seen, |e| matches!(e, WebKitEvent::PersonInput)),
            );

            let mouse_seen: Seen = Arc::new(Mutex::new(Vec::new()));
            let mouse_tab = TabId::new("mouse-native");
            let mouse_handle = page::open(spec(&mouse_tab, format!("{base}/"), &mouse_seen));
            let mouse_loaded = wait(5, || {
                any(
                    &mouse_seen,
                    |e| matches!(e, WebKitEvent::Navigation(n) if !n.loading && n.title == "Native test"),
                )
            });
            let clicked = if let Some(handle) = mouse_handle {
                let web = handle.0.cast::<AnyObject>();
                unsafe {
                    let click: Retained<AnyObject> = msg_send![
                        class!(NSEvent),
                        mouseEventWithType: objc2_app_kit::NSEventType::LeftMouseDown,
                        location: NSPoint::new(10.0, 10.0),
                        modifierFlags: objc2_app_kit::NSEventModifierFlags::empty(),
                        timestamp: 0.0f64,
                        windowNumber: 0isize,
                        context: std::ptr::null::<AnyObject>(),
                        eventNumber: 0isize,
                        clickCount: 1isize,
                        pressure: 1.0f32
                    ];
                    let _: () = msg_send![web, mouseDown: &*click];
                }
                wait(2, || {
                    any(&mouse_seen, |e| matches!(e, WebKitEvent::PersonInput))
                })
            } else {
                false
            };
            page::close(&mouse_tab);
            run.check(
                "ArdiaWKWebView reports a click in the page as the person's own input",
                mouse_loaded && clicked,
            );
        }

        if part.is_none() {
            for (_, group) in GROUP_PARTS.iter().flat_map(|(_, groups)| *groups) {
                group(&mut run, &base, &server);
            }
        }
        report(&run, &scratch)
    }
}
