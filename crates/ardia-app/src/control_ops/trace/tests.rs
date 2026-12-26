use super::*;

const PAGE: &str = "https://site.test/heavy";
const FRAME: &str = "5E0438E51CA9D909E3A514AD2DC25C50";

fn navigation(ts: u64, url: &str, id: &str) -> Value {
    json!({ "name": "navigationStart", "ph": "R", "ts": ts, "pid": 47627, "tid": 1, "args": {
        "frame": FRAME,
        "data": { "documentLoaderURL": url, "isLoadingMainFrame": true, "isOutermostMainFrame": true, "navigationId": id }
    } })
}

fn request(ts: u64, id: &str) -> Value {
    json!({ "name": "ResourceSendRequest", "ph": "I", "ts": ts, "pid": 47627, "tid": 1, "args": {
        "data": { "frame": FRAME, "requestId": id, "url": format!("{PAGE}/{id}") }
    } })
}

fn answer(trace: &[Value]) -> (Value, Value) {
    let mut held = Trace::within(MAX_TRACE_BYTES);
    held.absorb(trace.to_vec());
    let result = analyze_trace(held);
    (
        result["navigation"]["url"].clone(),
        result["counts"]["requests"].clone(),
    )
}

#[test]
fn an_entry_without_an_address_never_ends_the_page_load() {
    let load = [
        request(2_533_840_000, "image"),
        request(2_535_900_000, "data"),
    ];
    for empty_at in [2_533_820_288, 2_533_820_580, 2_533_820_652, 2_533_822_872] {
        let mut trace = vec![
            navigation(2_533_820_580, PAGE, "AEF28E71"),
            navigation(empty_at, "", "4D99AED7"),
        ];
        trace.extend(load.clone());
        assert_eq!(
            answer(&trace),
            (json!(PAGE), json!(2)),
            "empty at {empty_at}"
        );
    }
}

#[test]
fn the_next_page_with_any_address_ends_the_page_load() {
    for next in ["https://site.test/next", "file:///next.html", "about:blank"] {
        let trace = [
            navigation(3_629_403_180, PAGE, "55F5F28A"),
            request(3_629_410_000, "own"),
            navigation(3_629_829_844, "", "B6DC0083"),
            navigation(3_629_830_136, next, "8F5DD403"),
            request(3_629_850_000, "of the next page"),
        ];
        assert_eq!(answer(&trace), (json!(PAGE), json!(1)), "{next}");
    }
}

#[test]
fn a_trace_stops_growing_at_its_byte_limit_and_says_so() {
    const LIMIT: usize = 64 * 1024;
    let mut sent = request(2, "image");
    sent["args"]["data"]["url"] = json!(format!("{PAGE}/{}", "x".repeat(2_000)));
    let mut held = Trace::within(LIMIT);
    held.absorb(vec![navigation(1, PAGE, "A"), sent.clone()]);
    assert!(!held.truncated);
    for _ in 0..500 {
        held.absorb(vec![sent.clone()]);
        let kept: usize = held.events.iter().map(Ev::bytes).sum();
        assert_eq!(kept, held.bytes, "the count matches what is really kept");
        assert!(kept <= LIMIT);
    }
    assert!((10..100).contains(&held.events.len()));
    let result = analyze_trace(held);
    assert_eq!(result["truncated"], true);
    assert_eq!(result["navigation"]["url"], PAGE, "what came first is kept");
}

#[test]
fn a_trace_takes_a_million_entries_and_says_so_when_one_more_comes() {
    let mut held = Trace::within(MAX_TRACE_BYTES);
    held.absorb(vec![Value::Null; MAX_TRACE_EVENTS]);
    assert_eq!((held.taken(), held.truncated), (MAX_TRACE_EVENTS, false));
    held.absorb(vec![Value::Null]);
    assert_eq!((held.taken(), held.truncated), (MAX_TRACE_EVENTS, true));
}

#[test]
fn a_page_load_that_no_longer_fits_never_lends_its_tasks_to_the_page_before_it() {
    let task = |ts: u64| json!({ "name": "RunTask", "ph": "X", "ts": ts, "dur": 90_000, "pid": 47627, "tid": 1 });
    let next = format!("https://site.test/{}", "n".repeat(64 * 1024));
    let mut held = Trace::within(64 * 1024);
    held.absorb(vec![
        navigation(1, PAGE, "A"),
        task(1_000),
        navigation(200_000, &next, "B"),
        task(300_000),
    ]);
    held.absorb(vec![task(400_000)]);
    let result = analyze_trace(held);
    assert_eq!(result["truncated"], true);
    assert_eq!(result["counts"]["longTasks"], 1);
}

#[test]
fn only_the_details_the_analysis_reads_are_held() {
    let stack = json!([{ "functionName": "f", "url": "u".repeat(10_000) }]);
    let mut held = Trace::within(MAX_TRACE_BYTES);
    held.absorb(vec![
        json!({ "name": "Commit", "ph": "X", "ts": 1, "args": { "data": { "stackTrace": stack } } }),
        json!({ "name": "Layout", "ph": "X", "ts": 2, "args": { "beginData": { "stackTrace": stack } } }),
        json!({ "name": "FunctionCall", "ph": "X", "ts": 3, "args": { "data": { "url": "a.js", "scriptId": "7", "stackTrace": stack } } }),
    ]);
    assert_eq!(held.events.len(), 3, "every entry still counts");
    assert!(held.events[0].args.is_none() && held.events[1].args.is_none());
    assert_eq!(
        held.events[2].args.as_deref(),
        Some(&json!({ "data": { "url": "a.js" } }))
    );
}

#[test]
fn every_event_the_analysis_looks_for_keeps_its_details() {
    let mut names: Vec<&str> = Vec::new();
    let mut prefixes: Vec<&str> = Vec::new();
    for source in [include_str!("../trace.rs"), include_str!("kept.rs")] {
        for (at, read) in source.match_indices(".name") {
            let before = source[..at].trim_end_matches(|c: char| c.is_alphanumeric() || c == '_');
            let after = &source[at + read.len()..];
            let quoted = |lead: &str| after.strip_prefix(lead)?.split('"').next();
            if let Some(name) = quoted(" == \"").or_else(|| quoted(" != \"")) {
                names.push(name);
            } else if let Some(prefix) = quoted(".starts_with(\"") {
                prefixes.push(prefix);
            } else if after.starts_with(" == THREAD_NAME") {
                names.push(THREAD_NAME);
            } else if before.ends_with("TASKS.contains(&") {
                names.extend(TASKS);
            } else if before.ends_with("ATTRIBUTABLE.contains(&") {
                names.extend(ATTRIBUTABLE);
            } else {
                let line = source[..at].lines().count();
                assert!(
                    before.ends_with("\"activity\": "),
                    "line {line} reads a name this test can't follow"
                );
            }
        }
    }
    for name in [THREAD_NAME, TASKS[0], ATTRIBUTABLE[0], "LayoutShift"] {
        assert!(names.contains(&name), "{name} is no longer looked for");
    }
    assert!(!prefixes.is_empty());
    for prefix in prefixes {
        assert!(
            names.iter().any(|name| name.starts_with(prefix)),
            "{prefix}"
        );
    }
    for name in names {
        let args = json!({ "data": { "url": PAGE } });
        let mut held = Trace::within(MAX_TRACE_BYTES);
        held.absorb(vec![json!({ "name": name, "ts": 1, "args": args })]);
        assert_eq!(held.events[0].name, name, "{name} is dropped on arrival");
        assert_eq!(held.events[0].args.as_deref(), Some(&args), "{name}");
    }
}
