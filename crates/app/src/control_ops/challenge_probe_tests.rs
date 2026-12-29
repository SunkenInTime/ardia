use serde_json::{Value, json};

use super::{Found, merged, probe_expression};

const ANCHOR: &str =
    "https://www.google.com/recaptcha/api2/anchor?ar=1&k=site-key&hl=en&v=abc&size=normal";
const INVISIBLE_ANCHOR: &str =
    "https://www.google.com/recaptcha/api2/anchor?ar=1&k=site-key&hl=en&v=abc&size=invisible";
const BFRAME: &str = "https://www.google.com/recaptcha/api2/bframe?hl=en&v=abc&k=site-key";
const TURNSTILE: &str = "https://challenges.cloudflare.com/cdn-cgi/challenge-platform/h/b/turnstile/if/ov2/av0/rcv0/0/abc/0x4AAAAAAA/auto/normal/auto/";
const PAGE: &str = "https://shop.example/login";

fn hcaptcha(id: &str, frame: &str) -> String {
    format!(
        "https://newassets.hcaptcha.com/captcha/v1/abc/static/hcaptcha.html#frame={frame}&id={id}&host=shop.example&sitekey=key"
    )
}

fn el(tag: &str, attrs: Value, area: [i64; 4], children: Vec<Value>) -> Value {
    json!({ "tag": tag, "attrs": attrs, "box": area, "children": children })
}

fn styled(mut node: Value, style: Value) -> Value {
    node["style"] = style;
    node
}

fn valued(mut node: Value, value: &str) -> Value {
    node["value"] = json!(value);
    node
}

fn hidden_field(tag: &str, name: &str, value: &str) -> Value {
    valued(
        styled(
            el(tag, json!({ "name": name }), [0, 0, 0, 0], vec![]),
            json!({ "display": "none" }),
        ),
        value,
    )
}

fn recaptcha_token(value: &str) -> Value {
    let mut field = hidden_field("textarea", "g-recaptcha-response", value);
    field["attrs"]["id"] = json!("g-recaptcha-response");
    field
}

fn page(nodes: Vec<Value>) -> Value {
    json!({ "url": PAGE, "top": true, "width": 1280, "height": 800, "nodes": nodes })
}

fn child(url: &str, width: i64, height: i64, nodes: Vec<Value>) -> Value {
    json!({ "url": url, "top": false, "width": width, "height": height, "nodes": nodes })
}

fn probed(frames: Vec<Value>) -> Vec<Value> {
    let dir = tempfile::tempdir().expect("a scratch folder");
    let plan = dir.path().join("plan.json");
    std::fs::write(
        &plan,
        json!({ "expression": probe_expression(), "frames": frames }).to_string(),
    )
    .expect("write the plan");
    let harness = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/control_ops/fixtures/challenge_dom.mjs");
    let output = std::process::Command::new("node")
        .arg(harness)
        .arg(&plan)
        .output()
        .expect("node runs the probe");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("the probe answers json")
}

fn detect(frames: Vec<Value>) -> Found {
    merged(&probed(frames))
}

type Verdict = (
    Option<&'static str>,
    Option<&'static str>,
    Option<&'static str>,
);

fn verdict(found: &Found) -> Verdict {
    (
        found.provider().map(|row| row.provider),
        found.provider().map(|row| row.kind),
        found.state(),
    )
}

const NOTHING: Verdict = (None, None, None);

fn recaptcha_widget(area: [i64; 4], token: &str) -> Vec<Value> {
    vec![
        el(
            "div",
            json!({ "class": "g-recaptcha", "data-sitekey": "site-key" }),
            area,
            vec![el("iframe", json!({ "src": ANCHOR }), area, vec![])],
        ),
        recaptcha_token(token),
    ]
}

#[test]
fn a_visible_open_widget_is_found_for_each_provider() {
    let shown = [20, 300, 304, 78];
    let found = detect(vec![page(recaptcha_widget(shown, ""))]);
    assert_eq!(
        verdict(&found),
        (Some("recaptcha"), Some("checkbox"), Some("open"))
    );
    assert_eq!(found.frame.as_deref(), Some(ANCHOR));
    assert_eq!(
        found.area,
        Some(json!({ "x": 20, "y": 300, "width": 304, "height": 78 }))
    );

    let found = detect(vec![page(vec![el(
        "div",
        json!({}),
        [440, 100, 400, 580],
        vec![el(
            "iframe",
            json!({ "src": BFRAME }),
            [440, 100, 400, 580],
            vec![],
        )],
    )])]);
    assert_eq!(
        verdict(&found),
        (Some("recaptcha"), Some("image"), Some("open"))
    );

    let checkbox = hcaptcha("a", "checkbox");
    let found = detect(vec![page(vec![
        el(
            "div",
            json!({ "class": "h-captcha", "data-sitekey": "key" }),
            shown,
            vec![el("iframe", json!({ "src": checkbox }), shown, vec![])],
        ),
        hidden_field("textarea", "h-captcha-response", ""),
    ])]);
    assert_eq!(
        verdict(&found),
        (Some("hcaptcha"), Some("checkbox"), Some("open"))
    );
    assert_eq!(found.frame.as_deref(), Some(checkbox.as_str()));

    let found = detect(vec![page(vec![
        el(
            "div",
            json!({ "class": "cf-turnstile", "data-sitekey": "0x4AAAAAAA" }),
            [20, 300, 300, 65],
            vec![el(
                "iframe",
                json!({ "src": TURNSTILE }),
                [20, 300, 300, 65],
                vec![],
            )],
        ),
        hidden_field("input", "cf-turnstile-response", ""),
    ])]);
    assert_eq!(
        verdict(&found),
        (Some("turnstile"), Some("checkbox"), Some("open"))
    );
}

#[test]
fn hidden_faded_empty_and_offscreen_widgets_are_ignored() {
    let shown = [20, 300, 304, 78];
    let mut undisplayed = recaptcha_widget(shown, "");
    undisplayed[0]["style"] = json!({ "display": "none" });
    let mut invisible = recaptcha_widget(shown, "");
    invisible[0]["style"] = json!({ "visibility": "hidden" });
    let faded = vec![styled(
        el("section", json!({}), shown, recaptcha_widget(shown, "")),
        json!({ "opacity": 0 }),
    )];
    let cases = [
        ("display: none", undisplayed),
        ("visibility: hidden", invisible),
        ("an ancestor at opacity 0", faded),
        ("zero size", recaptcha_widget([20, 300, 0, 0], "")),
        (
            "left of the viewport",
            recaptcha_widget([-400, 300, 304, 78], ""),
        ),
        (
            "below the viewport",
            recaptcha_widget([20, 900, 304, 78], ""),
        ),
        ("one pixel tall", recaptcha_widget([20, 300, 304, 1], "")),
    ];
    for (why, nodes) in cases {
        let found = detect(vec![page(nodes)]);
        assert_eq!(verdict(&found), NOTHING, "{why}: {found:?}");
    }
}

#[test]
fn a_filled_token_or_ticked_box_is_solved_and_an_open_widget_beside_a_solved_one_wins() {
    let shown = [20, 300, 304, 78];
    let found = detect(vec![page(recaptcha_widget(shown, "03AFcWeA-token"))]);
    assert_eq!(
        verdict(&found),
        (Some("recaptcha"), Some("checkbox"), Some("solved"))
    );

    let ticked = el(
        "span",
        json!({ "id": "recaptcha-anchor", "aria-checked": "true" }),
        [0, 0, 28, 28],
        vec![],
    );
    let found = detect(vec![
        page(vec![el("iframe", json!({ "src": ANCHOR }), shown, vec![])]),
        child(ANCHOR, 304, 78, vec![ticked]),
    ]);
    assert_eq!(
        verdict(&found),
        (Some("recaptcha"), Some("checkbox"), Some("solved"))
    );

    let first = ANCHOR.replace("site-key", "first");
    let second = ANCHOR.replace("site-key", "second");
    let form = |src: &str, y: i64, token: &str| {
        el(
            "form",
            json!({}),
            [0, y, 400, 120],
            vec![
                el(
                    "div",
                    json!({ "class": "g-recaptcha" }),
                    [20, y + 10, 304, 78],
                    vec![el(
                        "iframe",
                        json!({ "src": src }),
                        [20, y + 10, 304, 78],
                        vec![],
                    )],
                ),
                recaptcha_token(token),
            ],
        )
    };
    for nodes in [
        vec![form(&first, 100, "03AF-solved"), form(&second, 300, "")],
        vec![form(&second, 100, ""), form(&first, 300, "03AF-solved")],
    ] {
        let found = detect(vec![page(nodes)]);
        assert_eq!(
            verdict(&found),
            (Some("recaptcha"), Some("checkbox"), Some("open"))
        );
        assert_eq!(found.frame.as_deref(), Some(second.as_str()));
    }

    let shared = detect(vec![page(vec![el(
        "form",
        json!({}),
        [0, 100, 400, 300],
        vec![
            el(
                "div",
                json!({ "class": "g-recaptcha" }),
                [20, 110, 304, 78],
                vec![el(
                    "iframe",
                    json!({ "src": first }),
                    [20, 110, 304, 78],
                    vec![],
                )],
            ),
            el(
                "div",
                json!({ "class": "g-recaptcha" }),
                [20, 210, 304, 78],
                vec![el(
                    "iframe",
                    json!({ "src": second }),
                    [20, 210, 304, 78],
                    vec![],
                )],
            ),
            recaptcha_token("03AF-whose"),
        ],
    )])]);
    assert_eq!(
        verdict(&shared),
        (Some("recaptcha"), Some("checkbox"), Some("open")),
        "a token two widgets share solves neither"
    );
}

#[test]
fn a_frame_with_no_room_to_draw_shows_no_widget() {
    for (width, expected) in [
        (0, NOTHING),
        (304, (Some("recaptcha"), Some("checkbox"), Some("open"))),
    ] {
        let found = detect(vec![json!({
            "url": ANCHOR, "top": true, "width": width, "height": 78, "nodes": [],
        })]);
        assert_eq!(
            verdict(&found),
            expected,
            "a {width} px wide frame: {found:?}"
        );
    }
}

#[test]
fn invisible_recaptcha_and_hcaptcha_are_no_widget_until_their_puzzle_opens() {
    let badge = |extra: Vec<Value>| {
        let mut nodes = vec![
            el(
                "div",
                json!({ "class": "grecaptcha-badge" }),
                [1020, 700, 256, 60],
                vec![el(
                    "iframe",
                    json!({ "src": INVISIBLE_ANCHOR }),
                    [1020, 700, 256, 60],
                    vec![],
                )],
            ),
            recaptcha_token(""),
        ];
        nodes.extend(extra);
        nodes
    };
    let v3 = detect(vec![
        page(badge(vec![])),
        child(INVISIBLE_ANCHOR, 256, 60, vec![]),
    ]);
    assert_eq!(verdict(&v3), NOTHING, "reCAPTCHA v3: {v3:?}");

    let bound_button = detect(vec![page(badge(vec![el(
        "button",
        json!({ "class": "g-recaptcha", "data-sitekey": "site-key" }),
        [20, 300, 120, 40],
        vec![],
    )]))]);
    assert_eq!(verdict(&bound_button), NOTHING, "{bound_button:?}");

    let invisible_div = detect(vec![page(badge(vec![el(
        "div",
        json!({ "class": "g-recaptcha", "data-size": "invisible" }),
        [20, 300, 304, 78],
        vec![],
    )]))]);
    assert_eq!(verdict(&invisible_div), NOTHING, "{invisible_div:?}");

    let quiet = hcaptcha("a", "checkbox-invisible");
    let puzzle = hcaptcha("a", "challenge");
    let hcaptcha_page = |puzzle_style: Value| {
        page(vec![
            el(
                "div",
                json!({ "class": "h-captcha", "data-size": "invisible" }),
                [20, 300, 300, 80],
                vec![el(
                    "iframe",
                    json!({ "src": quiet }),
                    [20, 300, 300, 80],
                    vec![],
                )],
            ),
            styled(
                el(
                    "iframe",
                    json!({ "src": puzzle }),
                    [400, 50, 400, 600],
                    vec![],
                ),
                puzzle_style,
            ),
            hidden_field("textarea", "h-captcha-response", ""),
        ])
    };
    let waiting = detect(vec![
        hcaptcha_page(json!({ "visibility": "hidden" })),
        child(&quiet, 300, 80, vec![]),
    ]);
    assert_eq!(
        verdict(&waiting),
        NOTHING,
        "invisible hCaptcha: {waiting:?}"
    );

    let opened = detect(vec![
        hcaptcha_page(json!({})),
        child(&quiet, 300, 80, vec![]),
    ]);
    assert_eq!(
        verdict(&opened),
        (Some("hcaptcha"), Some("image"), Some("open"))
    );
}

#[test]
fn a_provider_named_only_in_another_address_is_no_challenge() {
    let shown = [20, 300, 304, 78];
    let spoofs = [
        "https://evil.example/frame?next=https://www.google.com/recaptcha/api2/anchor?k=x",
        "https://google.com.evil.example/recaptcha/api2/anchor?k=x",
        "https://evil.example/recaptcha/api2/bframe?via=recaptcha.net",
        "https://evil.example/hcaptcha.com/static#frame=checkbox",
        "https://evil.example/?u=challenges.cloudflare.com",
        "https://evil.example/?u=funcaptcha.com",
        "https://evil.example/?u=arkoselabs.com",
    ];
    for spoof in spoofs {
        let found = detect(vec![
            page(vec![el("iframe", json!({ "src": spoof }), shown, vec![])]),
            child(spoof, 304, 78, vec![]),
        ]);
        assert_eq!(verdict(&found), NOTHING, "{spoof}: {found:?}");
    }

    let subdomain = "https://recaptcha.google.com/recaptcha/api2/anchor?k=x";
    let found = detect(vec![page(vec![el(
        "iframe",
        json!({ "src": subdomain }),
        shown,
        vec![],
    )])]);
    assert_eq!(
        verdict(&found),
        (Some("recaptcha"), Some("checkbox"), Some("open")),
        "a provider's own subdomain still counts"
    );
}

#[test]
fn a_child_frame_counts_only_while_the_iframe_showing_it_is_visible() {
    let shown = [20, 300, 304, 78];
    let box_of = |checked: &str| {
        el(
            "div",
            json!({ "id": "checkbox", "aria-checked": checked }),
            [10, 20, 28, 28],
            vec![],
        )
    };
    let lone = hcaptcha("a", "checkbox");
    for (style, expected) in [
        (
            json!({}),
            (Some("hcaptcha"), Some("checkbox"), Some("open")),
        ),
        (json!({ "visibility": "hidden" }), NOTHING),
    ] {
        let found = detect(vec![
            page(vec![styled(
                el("iframe", json!({ "src": lone }), shown, vec![]),
                style.clone(),
            )]),
            child(&lone, 304, 78, vec![box_of("false")]),
        ]);
        assert_eq!(verdict(&found), expected, "iframe style {style}: {found:?}");
    }

    let solved = hcaptcha("a", "checkbox");
    let twin = hcaptcha("b", "checkbox");
    for (twin_style, expected) in [
        (json!({ "visibility": "hidden" }), Some("solved")),
        (json!({}), Some("open")),
    ] {
        let found = detect(vec![
            page(vec![
                el("iframe", json!({ "src": solved }), shown, vec![]),
                styled(
                    el("iframe", json!({ "src": twin }), [20, 400, 304, 78], vec![]),
                    twin_style.clone(),
                ),
            ]),
            child(&solved, 304, 78, vec![box_of("true")]),
            child(&twin, 304, 78, vec![box_of("false")]),
        ]);
        assert_eq!(
            found.state(),
            expected,
            "twin style {twin_style}: {found:?}"
        );
    }

    let redirected = format!("{TURNSTILE}redirected/");
    let found = detect(vec![
        page(vec![el(
            "iframe",
            json!({ "src": TURNSTILE }),
            [20, 300, 300, 65],
            vec![],
        )]),
        child(&redirected, 300, 65, vec![]),
    ]);
    assert_eq!(
        verdict(&found),
        (Some("turnstile"), Some("checkbox"), Some("open"))
    );
}

#[test]
fn a_solved_turnstile_wrapper_and_its_iframe_are_one_widget() {
    let turnstile = |id: &str| TURNSTILE.replace("abc", id);
    let wrapper = |src: &str, y: i64, token: &str| {
        el(
            "form",
            json!({}),
            [0, y, 400, 120],
            vec![el(
                "div",
                json!({ "class": "cf-turnstile", "data-sitekey": "0x4AAAAAAA" }),
                [20, y + 10, 300, 65],
                vec![
                    el(
                        "iframe",
                        json!({ "src": src }),
                        [20, y + 10, 300, 65],
                        vec![],
                    ),
                    hidden_field("input", "cf-turnstile-response", token),
                ],
            )],
        )
    };
    let solved = turnstile("solved");
    let found = detect(vec![
        page(vec![wrapper(&solved, 100, "0.turnstile-token")]),
        child(&solved, 300, 65, vec![]),
    ]);
    assert_eq!(
        verdict(&found),
        (Some("turnstile"), Some("checkbox"), Some("solved")),
        "{found:?}"
    );
    assert_eq!(found.frame.as_deref(), Some(solved.as_str()));
    assert_eq!(
        found.area,
        Some(json!({ "x": 20, "y": 110, "width": 300, "height": 65 }))
    );

    let open = turnstile("open");
    for nodes in [
        vec![
            wrapper(&solved, 100, "0.turnstile-token"),
            wrapper(&open, 300, ""),
        ],
        vec![
            wrapper(&open, 100, ""),
            wrapper(&solved, 300, "0.turnstile-token"),
        ],
    ] {
        let found = detect(vec![
            page(nodes),
            child(&solved, 300, 65, vec![]),
            child(&open, 300, 65, vec![]),
        ]);
        assert_eq!(
            verdict(&found),
            (Some("turnstile"), Some("checkbox"), Some("open")),
            "{found:?}"
        );
        assert_eq!(found.frame.as_deref(), Some(open.as_str()));
    }
}

fn geetest_widget(y: i64, marker: Option<&str>) -> Value {
    let inner = match marker {
        Some(class) => vec![el(
            "div",
            json!({ "class": class }),
            [30, y + 10, 200, 40],
            vec![],
        )],
        None => vec![],
    };
    el(
        "div",
        json!({ "class": "geetest_holder" }),
        [20, y, 300, 60],
        inner,
    )
}

#[test]
fn a_geetest_success_marker_solves_only_its_own_widget() {
    for marker in ["geetest_success", "geetest_lock_success"] {
        let lone = detect(vec![page(vec![geetest_widget(100, Some(marker))])]);
        assert_eq!(
            verdict(&lone),
            (Some("geetest"), Some("slider"), Some("solved")),
            "{marker} on a lone widget"
        );
        for nodes in [
            vec![geetest_widget(100, Some(marker)), geetest_widget(300, None)],
            vec![geetest_widget(100, None), geetest_widget(300, Some(marker))],
        ] {
            let found = detect(vec![page(nodes)]);
            assert_eq!(
                verdict(&found),
                (Some("geetest"), Some("slider"), Some("open")),
                "{marker} in one widget leaves its open sibling open"
            );
        }
        let both = detect(vec![page(vec![
            geetest_widget(100, Some(marker)),
            geetest_widget(300, Some(marker)),
        ])]);
        assert_eq!(
            verdict(&both),
            (Some("geetest"), Some("slider"), Some("solved")),
            "{marker} in every widget"
        );
    }
    let stray = detect(vec![page(vec![
        geetest_widget(100, None),
        geetest_widget(300, None),
        el(
            "div",
            json!({ "class": "geetest_success" }),
            [20, 500, 200, 40],
            vec![],
        ),
    ])]);
    assert_eq!(
        verdict(&stray),
        (Some("geetest"), Some("slider"), Some("open")),
        "a marker outside both widgets solves neither"
    );
    let interstitial = detect(vec![page(vec![
        el(
            "div",
            json!({ "id": "challenge-stage" }),
            [340, 200, 600, 80],
            vec![],
        ),
        el(
            "form",
            json!({ "id": "challenge-form" }),
            [340, 300, 600, 40],
            vec![],
        ),
        el(
            "span",
            json!({ "id": "challenge-success-text" }),
            [340, 360, 300, 24],
            vec![],
        ),
    ])]);
    assert_eq!(
        verdict(&interstitial),
        (Some("cloudflare"), Some("interstitial"), Some("solved")),
        "an interstitial's success text speaks for the whole page"
    );
}
