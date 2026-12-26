use std::collections::HashMap;

use parking_lot::Mutex;
use serde_json::{Map, Value, json};

pub const ASKED_KINDS: [&str; 4] = ["camera", "microphone", "location", "notifications"];
pub const SITE_RULES: [&str; 6] = [
    "popups",
    "javascript",
    "images",
    "cookies",
    "autoplay",
    "clipboard",
];
pub const SOUND: &str = "sound";
pub const POLICY_KINDS: [&str; 6] = [
    "javascript",
    "images",
    "cookies",
    "autoplay",
    "clipboard",
    "sound",
];

pub const CLIPBOARD_GUARD: &str = r#"(() => {
  const clipboard = navigator.clipboard;
  const proto = clipboard && Object.getPrototypeOf(clipboard);
  if (!proto) return;
  for (const name of ["read", "readText"]) {
    if (typeof proto[name] !== "function") continue;
    Object.defineProperty(proto, name, {
      configurable: true, writable: true,
      value: { [name]() { return Promise.reject(new DOMException("Read permission denied.", "NotAllowedError")); } }[name],
    });
  }
})();"#;

pub const AUTOPLAY_GUARD: &str = "window.__ardia?.blockAutoplay();";
pub const PUSHED_ADDRESSES: &str = r#"(() => {
  if (window.navigation) return;
  const apply = Reflect.apply;
  const dispatch = EventTarget.prototype.dispatchEvent;
  const Told = Event;
  const doc = document;
  const telling = (name, change) =>
    new Proxy(change, {
      apply(change, self, args) {
        apply(dispatch, doc, [new Told("ardia:address-look")]);
        const result = apply(change, self, args);
        apply(dispatch, doc, [new Told(name)]);
        return result;
      },
    });
  History.prototype.pushState = telling("ardia:address-pushed", History.prototype.pushState);
  History.prototype.replaceState = telling("ardia:address-look", History.prototype.replaceState);
})();"#;
pub const SHADOW_ROOTS: &str = r#"(() => {
  const apply = Reflect.apply;
  const dispatch = EventTarget.prototype.dispatchEvent;
  const append = Node.prototype.appendChild;
  const remove = Element.prototype.remove;
  const Told = MouseEvent;
  const doc = document;
  const create = Document.prototype.createElement;
  const line = doc.createElement("i");
  const handOver = () => !apply(dispatch, doc, [new Told("ardia:shadow-line", { relatedTarget: line, cancelable: true })]);
  if (!handOver()) doc.addEventListener("ardia:shadow-ask", handOver, { once: true });
  Element.prototype.attachShadow = new Proxy(Element.prototype.attachShadow, {
    apply(attach, self, args) {
      const root = apply(attach, self, args);
      const probe = apply(create, doc, ["i"]);
      apply(dispatch, line, [new Told("ardia:shadow-probe", { relatedTarget: probe })]);
      apply(append, root, [probe]);
      apply(dispatch, probe, [new Told("ardia:shadow-root")]);
      apply(remove, probe, []);
      return root;
    },
  });
})();"#;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Autoplay {
    Allow = 1,
    Deny = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutoplayRule {
    Default,
    Chosen,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SitePolicy {
    pub javascript: bool,
    pub images: bool,
    pub cookies: bool,
    pub clipboard: String,
    pub autoplay: Option<Autoplay>,
    pub autoplay_rule: AutoplayRule,
}

impl Default for SitePolicy {
    fn default() -> Self {
        Self {
            javascript: true,
            images: true,
            cookies: true,
            clipboard: "ask".into(),
            autoplay: None,
            autoplay_rule: AutoplayRule::Default,
        }
    }
}

static BLOCK_AUTOPLAY_EVERYWHERE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub fn block_autoplay_everywhere(on: bool) -> bool {
    BLOCK_AUTOPLAY_EVERYWHERE.swap(on, std::sync::atomic::Ordering::Relaxed) != on
}

impl SitePolicy {
    pub fn blocks_autoplay(&self) -> bool {
        let everywhere = BLOCK_AUTOPLAY_EVERYWHERE.load(std::sync::atomic::Ordering::Relaxed);
        self.autoplay == Some(Autoplay::Deny)
            || (everywhere && self.autoplay_rule == AutoplayRule::Default)
    }

    pub fn from_rules(rules: &Value) -> SitePolicy {
        let rules = rules
            .get("settings")
            .filter(|settings| settings.is_object())
            .unwrap_or(rules);
        let value = |kind: &str| rules.get(kind)?.get("value")?.as_str().map(str::to_owned);
        let chosen = |kind: &str| {
            rules
                .get(kind)
                .and_then(|r| r.get("isDefault"))
                .and_then(Value::as_bool)
                == Some(false)
        };
        let autoplay = if value("autoplay").as_deref() == Some("block") {
            Some(Autoplay::Deny)
        } else if chosen(SOUND) && value(SOUND).as_deref() == Some("allow") {
            Some(Autoplay::Allow)
        } else {
            None
        };
        SitePolicy {
            javascript: value("javascript").as_deref() != Some("block"),
            images: value("images").as_deref() != Some("block"),
            cookies: value("cookies").as_deref() != Some("block"),
            clipboard: value("clipboard").unwrap_or_else(|| "ask".into()),
            autoplay,
            autoplay_rule: if chosen("autoplay") {
                AutoplayRule::Chosen
            } else {
                AutoplayRule::Default
            },
        }
    }

    pub fn is_default(&self) -> bool {
        *self == SitePolicy::default()
    }
}

pub fn rule_default(kind: &str) -> &'static str {
    match kind {
        "popups" => "block",
        "clipboard" => "ask",
        _ => "allow",
    }
}

pub fn origin_of(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let host = parsed.host_str()?.to_ascii_lowercase();
    Some(match parsed.port() {
        Some(port) => format!("{}://{host}:{port}", parsed.scheme()),
        None => format!("{}://{host}", parsed.scheme()),
    })
}

pub fn cookie_filter(origin: &str) -> Option<String> {
    let parsed = url::Url::parse(origin).ok()?;
    let host = parsed.host_str()?;
    if host.is_empty()
        || !host
            .chars()
            .all(|c| c.is_alphanumeric() || c == '.' || c == '-')
    {
        return None;
    }
    let port = parsed.port().map(|p| format!(":{p}")).unwrap_or_default();
    Some(format!(
        "^{}://{}{port}[/?#]",
        parsed.scheme(),
        host.replace('.', "\\.")
    ))
}

pub fn cookie_rule_list(origin: &str) -> Option<String> {
    let filter = cookie_filter(origin)?;
    Some(
        json!([{ "trigger": { "url-filter": filter }, "action": { "type": "block-cookies" } }])
            .to_string(),
    )
}

pub fn cookie_rule_identifier(origin: &str) -> String {
    let mut out = String::from("cookies-");
    for scalar in origin.chars() {
        out.push_str(&format!("{:x}", scalar as u32));
    }
    out
}

#[derive(Default)]
struct Book {
    policies: HashMap<(String, String), SitePolicy>,
    private_choices: HashMap<(String, String, String), bool>,
}

static BOOK: Mutex<Option<Book>> = Mutex::new(None);

fn with_book<T>(run: impl FnOnce(&mut Book) -> T) -> T {
    let mut guard = BOOK.lock();
    run(guard.get_or_insert_with(Book::default))
}

pub fn is_private(profile: &str) -> bool {
    profile.contains('@')
}

fn private_base(profile: &str) -> String {
    crate::page::private_base(profile).to_owned()
}

pub fn remember_policy(profile: &str, origin: &str, rules: &Value) {
    let policy = SitePolicy::from_rules(rules);
    with_book(|book| {
        let key = (profile.to_owned(), origin.to_owned());
        if policy.is_default() {
            book.policies.remove(&key);
        } else {
            book.policies.insert(key, policy);
        }
    });
}

pub fn policy(profile: &str, origin: &str) -> SitePolicy {
    if is_private(profile) {
        return SitePolicy::from_rules(&Value::Object(private_rules(
            profile,
            origin,
            &POLICY_KINDS,
        )));
    }
    with_book(|book| {
        book.policies
            .get(&(profile.to_owned(), origin.to_owned()))
            .cloned()
            .unwrap_or_default()
    })
}

pub fn private_rules(profile: &str, origin: &str, kinds: &[&str]) -> Map<String, Value> {
    let base = private_base(profile);
    with_book(|book| {
        kinds
            .iter()
            .map(|kind| {
                let answer = book.private_choices.get(&(
                    base.clone(),
                    origin.to_owned(),
                    (*kind).to_owned(),
                ));
                let value = match answer {
                    Some(true) => "allow",
                    Some(false) => "block",
                    None if *kind == SOUND => "allow",
                    None if SITE_RULES.contains(kind) => rule_default(kind),
                    None => "ask",
                };
                (
                    (*kind).to_owned(),
                    json!({ "value": value, "isDefault": answer.is_none() }),
                )
            })
            .collect()
    })
}

pub fn private_settings(profile: &str, origin: &str) -> Value {
    let mut kinds: Vec<&str> = ASKED_KINDS.to_vec();
    kinds.push(SOUND);
    kinds.extend(SITE_RULES);
    Value::Object(private_rules(profile, origin, &kinds))
}

pub fn set_private_choice(profile: &str, origin: &str, kind: &str, value: &str) {
    let key = (private_base(profile), origin.to_owned(), kind.to_owned());
    with_book(|book| match value {
        "allow" => {
            book.private_choices.insert(key, true);
        }
        "block" => {
            book.private_choices.insert(key, false);
        }
        _ => {
            book.private_choices.remove(&key);
        }
    });
}

pub fn end_private_session(base: &str) {
    with_book(|book| {
        book.private_choices
            .retain(|(owner, _, _), _| owner != base)
    });
}

pub fn origins_from(value: &Value) -> Vec<String> {
    let list = value
        .get("origins")
        .and_then(Value::as_array)
        .or_else(|| value.as_array());
    list.map(|items| {
        items
            .iter()
            .filter_map(|item| {
                item.as_str()
                    .or_else(|| item.get("origin").and_then(Value::as_str))
                    .map(str::to_owned)
            })
            .collect()
    })
    .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn autoplay_is_blocked_by_a_site_or_everywhere_unless_the_site_was_allowed() {
        let rule = |value: &str, default: bool| {
            SitePolicy::from_rules(&json!({ "autoplay": { "value": value, "isDefault": default } }))
        };
        assert!(rule("block", false).blocks_autoplay());
        assert!(!rule("allow", true).blocks_autoplay());
        block_autoplay_everywhere(true);
        assert!(rule("allow", true).blocks_autoplay());
        assert!(SitePolicy::default().blocks_autoplay());
        assert!(!rule("allow", false).blocks_autoplay());
        block_autoplay_everywhere(false);
        assert!(!SitePolicy::default().blocks_autoplay());
    }

    #[test]
    fn a_blocked_site_plays_only_what_somebody_asked_for() {
        let tests =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/block_autoplay.test.mjs");
        let output = std::process::Command::new("node")
            .arg("--test")
            .arg(&tests)
            .output()
            .expect("node runs the autoplay rule's tests");
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn policies_follow_the_old_rules() {
        let rules = json!({
            "javascript": { "value": "block", "isDefault": false },
            "sound": { "value": "allow", "isDefault": false },
            "clipboard": { "value": "allow", "isDefault": false }
        });
        let policy = SitePolicy::from_rules(&rules);
        assert!(!policy.javascript);
        assert!(policy.images);
        assert_eq!(policy.autoplay, Some(Autoplay::Allow));
        assert_eq!(policy.clipboard, "allow");
        let blocked = SitePolicy::from_rules(&json!({ "autoplay": { "value": "block" } }));
        assert_eq!(blocked.autoplay, Some(Autoplay::Deny));
        assert!(SitePolicy::from_rules(&json!({})).is_default());
        let wrapped =
            SitePolicy::from_rules(&json!({ "settings": { "autoplay": { "value": "block" } } }));
        assert!(!wrapped.is_default());
    }

    #[test]
    fn private_choices_stay_in_memory_per_session() {
        let profile = "incognito:w1@work";
        set_private_choice(profile, "https://a.com", "popups", "allow");
        set_private_choice(profile, "https://a.com", "camera", "block");
        let settings = private_settings(profile, "https://a.com");
        assert_eq!(settings["popups"]["value"], "allow");
        assert_eq!(settings["camera"]["value"], "block");
        assert_eq!(settings["microphone"]["value"], "ask");
        assert_eq!(settings["sound"]["value"], "allow");
        assert_eq!(settings["clipboard"]["value"], "ask");
        assert_eq!(settings["javascript"]["isDefault"], true);
        assert_eq!(
            private_settings("incognito:w2@work", "https://a.com")["popups"]["value"],
            "allow"
        );
        assert_eq!(
            private_settings("incognito:w3@home", "https://a.com")["popups"]["value"],
            "block"
        );
        end_private_session("work");
        assert_eq!(
            private_settings(profile, "https://a.com")["popups"]["value"],
            "block"
        );
    }

    #[test]
    fn cookie_rules_match_the_old_filter() {
        assert_eq!(
            cookie_filter("https://a.b.com:8443").as_deref(),
            Some("^https://a\\.b\\.com:8443[/?#]")
        );
        assert_eq!(cookie_filter("https://"), None);
        assert_eq!(cookie_rule_identifier("ab"), "cookies-6162");
        remember_policy(
            "p",
            "https://x.com",
            &json!({ "images": { "value": "block" } }),
        );
        assert!(!policy("p", "https://x.com").images);
        remember_policy("p", "https://x.com", &json!({}));
        assert!(policy("p", "https://x.com").is_default());
        assert_eq!(
            origins_from(&json!(["https://a.com", { "origin": "https://b.com" }])),
            vec!["https://a.com", "https://b.com"]
        );
    }
}
