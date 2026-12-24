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
    let result = analyze_trace(&json!(trace));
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
