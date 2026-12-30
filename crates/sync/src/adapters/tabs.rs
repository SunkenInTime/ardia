use std::collections::HashSet;

use serde_json::{Map, Value, json};
use state::actions::{Action, NewTab};
use state::sync::SyncDoc;
use state::sync_engine::scope::{Adapter, ApplyRecords, ExtractContext, Extraction};
use state::sync_engine::title_rest::TitleRest;
use state::sync_engine::{IndexMap, IndexSet};
use state::windows::{Toast, ToastKind, WindowKind};
use state::{BrowserState, ProfileId, TabId, WindowId};

use super::{CycleContext, DEVICE, DEVICE_TABS, SEND};
use crate::summary;
use crate::{Scopes, profile_scope};
use state::sync_api::{DeviceKind, device_label, device_symbol};

pub use sync_protocol::tabs::{
    MAX_DEVICE_TABS, MAX_SENT_TITLE, MAX_SENT_URL, RECEIVED_KEPT_MS,
    SEND_LIFETIME_MS as SEND_KEPT_MS, is_web_url, sendable_url,
};
pub const SHOW_TAB_ACTION: &str = "showSyncedTab:";

#[derive(Clone, Debug, PartialEq)]
pub struct SendRecord {
    pub u: String,
    pub t: String,
    pub to: String,
    pub from: String,
    pub at: i64,
}

impl SendRecord {
    pub fn to_value(&self) -> Value {
        json!({ "u": self.u, "t": self.t, "to": self.to, "from": self.from, "at": self.at })
    }
}

pub fn send_record(value: Option<&Value>) -> Option<SendRecord> {
    let v = value?.as_object()?;
    let to = v.get("to")?.as_str()?.to_owned();
    let from = v.get("from")?.as_str()?.to_owned();
    let u = v
        .get("u")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let t: String = v
        .get("t")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .encode_utf16()
        .take(MAX_SENT_TITLE)
        .collect::<Vec<u16>>()
        .pipe_utf16();
    let at = v
        .get("at")
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite())
        .map_or(0, |n| n as i64);
    Some(SendRecord { u, t, to, from, at })
}

trait PipeUtf16 {
    fn pipe_utf16(self) -> String;
}

impl PipeUtf16 for Vec<u16> {
    fn pipe_utf16(self) -> String {
        String::from_utf16_lossy(&self)
    }
}

pub struct DeviceTabsAdapter {
    cx: CycleContext,
    profile: ProfileId,
    key: String,
    retired: bool,
}

impl DeviceTabsAdapter {
    pub fn new(cx: &CycleContext, profile: &ProfileId, retired: bool) -> Self {
        DeviceTabsAdapter {
            cx: cx.clone(),
            profile: profile.clone(),
            key: format!("{DEVICE_TABS}{}", cx.device_id),
            retired,
        }
    }
}

fn with_title_rest<T>(
    cx: &CycleContext,
    profile: &ProfileId,
    f: impl FnOnce(&mut TitleRest) -> T,
) -> T {
    let slot = format!("device-tab-titles:{}", profile.as_str());
    f(cx.memory.lock().slot::<TitleRest>(&slot))
}

pub fn device_tabs_value(state: &BrowserState, profile: &ProfileId, name: &str) -> Value {
    let mut open: Vec<&std::sync::Arc<state::tabs::Tab>> = state
        .tabs
        .values()
        .filter(|t| {
            t.profile_id == *profile
                && t.pin.is_none()
                && !t.page.is_asleep()
                && is_web_url(&t.url)
                && state
                    .windows
                    .get(&t.window_id)
                    .is_some_and(|w| w.kind != WindowKind::Incognito)
                && !t.live.peek
        })
        .collect();
    open.sort_by_key(|t| std::cmp::Reverse(t.last_active_at));
    let tabs: Vec<Value> = open
        .into_iter()
        .take(MAX_DEVICE_TABS)
        .map(|t| json!({ "u": t.url, "t": t.custom_title.clone().filter(|c| !c.is_empty()).unwrap_or_else(|| t.title.clone()) }))
        .collect();
    json!({ "n": name, "tabs": tabs })
}

impl Adapter for DeviceTabsAdapter {
    fn prefix(&self) -> &str {
        DEVICE_TABS
    }

    fn extracts_only_from(&self) -> Option<u64> {
        if self.retired {
            return None;
        }
        self.cx.view.profile_view(&self.profile)?;
        let waits = with_title_rest(&self.cx, &self.profile, |titles| titles.waits());
        (!waits).then(|| self.cx.view.state_token())
    }

    fn extract(&mut self, cx: &ExtractContext) -> Option<Extraction> {
        let mine = self.key.clone();
        if self.retired {
            return Some(Extraction::of(IndexMap::new()).ignoring(move |key| key != mine));
        }
        let state = self.cx.view.profile_view(&self.profile)?;
        let mut list = device_tabs_value(&state, &self.profile, &self.cx.device_name);
        let (told, now) = (cx.base(&mine), cx.now);
        let sends = with_title_rest(&self.cx, &self.profile, |titles| {
            titles.hold(&mut list, told.as_ref(), now)
        });
        let values = IndexMap::from_iter([(mine.clone(), list)]);
        let (cycle, profile, published) = (self.cx.clone(), self.profile.clone(), mine.clone());
        Some(
            Extraction::of(values)
                .ignoring(move |key| key != mine)
                .on_published(move |keys| {
                    if keys.contains(&published) {
                        with_title_rest(&cycle, &profile, |titles| titles.sent(sends, now));
                    }
                }),
        )
    }

    fn apply(
        &mut self,
        _visible: &IndexMap<String, Value>,
        _changed: &IndexSet<String>,
        _records: &ApplyRecords,
    ) -> bool {
        true
    }
}

fn ledger_of(doc: &SyncDoc, scope: &str) -> (Map<String, Value>, Map<String, Value>) {
    let ledger = doc.extra.get("sends").and_then(|s| s.get(scope));
    let outgoing = ledger
        .and_then(|l| l.get("outgoing"))
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let received = ledger
        .and_then(|l| l.get("received"))
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    (outgoing, received)
}

fn store_ledger(
    doc: &mut SyncDoc,
    scope: &str,
    outgoing: Map<String, Value>,
    received: Map<String, Value>,
) {
    let mut sends = doc
        .extra
        .get("sends")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    sends.insert(
        scope.to_owned(),
        json!({ "outgoing": outgoing, "received": received }),
    );
    doc.extra.insert("sends".into(), Value::Object(sends));
}

pub fn queue_send(
    doc: &mut SyncDoc,
    scopes: &Scopes,
    state: &BrowserState,
    tab: &TabId,
    device: &str,
    now: i64,
) -> bool {
    let Some(tab) = state.tab(tab.as_str()) else {
        return false;
    };
    let Some(link) = doc.profiles.get(tab.profile_id.as_str()).cloned() else {
        return false;
    };
    let Some(me) = doc.device_id.clone() else {
        return false;
    };
    if !sendable_url(&tab.url)
        || !summary::send_targets(doc, scopes, &tab.profile_id, now)
            .iter()
            .any(|d| d.id == device)
    {
        return false;
    }
    let title = tab
        .custom_title
        .clone()
        .filter(|c| !c.is_empty())
        .unwrap_or_else(|| tab.title.clone());
    let send = SendRecord {
        u: tab.url.clone(),
        t: title,
        to: device.to_owned(),
        from: me,
        at: now,
    };
    let scope = profile_scope(&link.sync_id);
    let (mut outgoing, received) = ledger_of(doc, &scope);
    outgoing.insert(
        format!("{SEND}{}", uuid::Uuid::new_v4().hyphenated()),
        send.to_value(),
    );
    store_ledger(doc, &scope, outgoing, received);
    true
}

pub fn record_open_tab_closes(doc: &mut SyncDoc, closes: &[(ProfileId, String)]) -> bool {
    let mut all = doc
        .extra
        .get("tabCloses")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mut changed = false;
    for (profile, key) in closes {
        let Some(link) = doc.profiles.get(profile.as_str()) else {
            continue;
        };
        let scope = profile_scope(&link.sync_id);
        let list = all.entry(scope).or_insert_with(|| json!([]));
        if let Some(list) = list.as_array_mut()
            && !list.iter().any(|k| k.as_str() == Some(key))
        {
            list.push(Value::String(key.clone()));
            changed = true;
        }
    }
    if changed {
        doc.extra.insert("tabCloses".into(), Value::Object(all));
    }
    changed
}

pub struct SentTabsAdapter {
    cx: CycleContext,
    profile: ProfileId,
    scope: String,
}

impl SentTabsAdapter {
    pub fn new(cx: &CycleContext, profile: &ProfileId) -> Self {
        let scope = cx
            .doc
            .lock()
            .profiles
            .get(profile.as_str())
            .map(|l| profile_scope(&l.sync_id))
            .unwrap_or_default();
        SentTabsAdapter {
            cx: cx.clone(),
            profile: profile.clone(),
            scope,
        }
    }

    fn deliver(&self, arrived: &[(String, SendRecord)]) -> Option<Vec<String>> {
        deliver_sent_tabs(&self.cx, &self.profile, arrived)
    }
}

impl Adapter for SentTabsAdapter {
    fn prefix(&self) -> &str {
        SEND
    }

    fn extract(&mut self, cx: &ExtractContext) -> Option<Extraction> {
        let device = self.cx.device_id.clone();
        let now = cx.now;
        let (mut outgoing, mut received) = ledger_of(&self.cx.doc.lock(), &self.scope);
        let mut values = IndexMap::new();
        for (key, send) in outgoing.clone() {
            let at = send_record(Some(&send)).map_or(0, |s| s.at);
            if cx.known(&key) {
                if !cx.queued(&key) {
                    outgoing.shift_remove(&key);
                }
            } else if now - at >= SEND_KEPT_MS {
                outgoing.shift_remove(&key);
            } else {
                values.insert(key, send);
            }
        }
        let awaits_receipt = |key: &str| {
            !cx.known(key)
                || [cx.base(key), cx.remote(key).cloned()]
                    .iter()
                    .any(|v| send_record(v.as_ref()).is_some_and(|s| s.to == device))
        };
        for (key, at) in received.clone() {
            let at = at.as_i64().unwrap_or(0);
            if (cx.known(&key) && cx.remote(&key).is_some_and(Value::is_null) && !cx.queued(&key))
                || (now - at > RECEIVED_KEPT_MS && !awaits_receipt(&key))
            {
                received.shift_remove(&key);
            }
        }
        let mut ignored: HashSet<String> = HashSet::new();
        let mut pending: Vec<(String, SendRecord)> = Vec::new();
        for key in cx.base_keys(SEND) {
            let ignore = match send_record(cx.base(&key).as_ref()) {
                None => true,
                Some(send) if send.to == device && send.from != device => {
                    if received.contains_key(&key) {
                        false
                    } else if sendable_url(&send.u) {
                        pending.push((key.clone(), send));
                        false
                    } else {
                        received.insert(key.clone(), Value::from(now));
                        false
                    }
                }
                Some(send) if send.to == device => !received.contains_key(&key),
                Some(send) if send.from == device => now - send.at < SEND_KEPT_MS,
                Some(_) => true,
            };
            if ignore {
                ignored.insert(key);
            }
        }
        if !pending.is_empty() {
            pending.sort_by(|a, b| a.1.at.cmp(&b.1.at).then(a.0.cmp(&b.0)));
            let delivered: HashSet<String> = self
                .deliver(&pending)
                .unwrap_or_default()
                .into_iter()
                .collect();
            for (key, _) in pending {
                if delivered.contains(&key) {
                    received.insert(key, Value::from(now));
                } else {
                    ignored.insert(key);
                }
            }
        }
        store_ledger(&mut self.cx.doc.lock(), &self.scope, outgoing, received);
        let doc = self.cx.doc.clone();
        let scope = self.scope.clone();
        Some(
            Extraction::of(values)
                .ignoring(move |key| ignored.contains(key))
                .on_published(move |keys| {
                    let mut doc = doc.lock();
                    let (mut outgoing, received) = ledger_of(&doc, &scope);
                    for key in keys {
                        outgoing.shift_remove(key);
                    }
                    store_ledger(&mut doc, &scope, outgoing, received);
                }),
        )
    }

    fn apply(
        &mut self,
        visible: &IndexMap<String, Value>,
        changed: &IndexSet<String>,
        records: &ApplyRecords,
    ) -> bool {
        let device = self.cx.device_id.clone();
        let (outgoing, mut received) = ledger_of(&self.cx.doc.lock(), &self.scope);
        let mut arrived: Vec<(String, SendRecord)> = Vec::new();
        let mut unusable = Vec::new();
        for key in changed {
            let Some(send) = send_record(visible.get(key)) else {
                continue;
            };
            if send.to != device || send.from == device || received.contains_key(key) {
                continue;
            }
            if sendable_url(&send.u) {
                arrived.push((key.clone(), send));
            } else {
                unusable.push(key.clone());
            }
        }
        arrived.sort_by(|a, b| a.1.at.cmp(&b.1.at).then(a.0.cmp(&b.0)));
        let mut all = true;
        if !arrived.is_empty() {
            let Some(delivered) = self.deliver(&arrived) else {
                return false;
            };
            all = delivered.len() == arrived.len();
            for key in &delivered {
                received.insert(key.clone(), Value::from(records.now));
                records.landed(key);
            }
        } else {
            let anchor_slot = sent_tab_anchor_slot(&self.profile);
            let mut memory = self.cx.memory.lock();
            let saved = memory.slot::<SentTabAnchors>(&anchor_slot);
            saved.deferred_keys.retain(|key| {
                !received.contains_key(key)
                    && send_record(visible.get(key)).is_some_and(|send| {
                        send.to == device && send.from != device && sendable_url(&send.u)
                    })
            });
            if saved.deferred_keys.is_empty() {
                saved.clear();
            }
        }
        for key in unusable {
            received.insert(key.clone(), Value::from(records.now));
            records.landed(&key);
        }
        store_ledger(&mut self.cx.doc.lock(), &self.scope, outgoing, received);
        all
    }
}

fn front_window_showing(state: &BrowserState, profile: &ProfileId) -> Option<WindowId> {
    let mut order: Vec<&WindowId> = state.focus_order.iter().collect();
    for id in state.window_order.iter() {
        if !order.contains(&id) {
            order.push(id);
        }
    }
    order
        .into_iter()
        .find(|id| {
            state
                .windows
                .get(*id)
                .is_some_and(|w| w.kind == WindowKind::Main && w.profile_id == *profile)
        })
        .cloned()
}

pub fn plural(count: usize, noun: &str) -> String {
    if count == 1 {
        format!("1 {noun}")
    } else {
        format!("{count} {noun}s")
    }
}

fn sent_tab_site(address: &str) -> Option<String> {
    let parsed = url::Url::parse(address).ok()?;
    let host = parsed.host_str()?;
    let host = host
        .strip_prefix("www.")
        .filter(|h| !h.is_empty())
        .unwrap_or(host);
    let site = state::omnibox::url::display_host(host);
    Some(match parsed.port() {
        Some(port) => format!("{site}:{port}"),
        None => site,
    })
}

pub fn received_toast_text(
    senders: &[(DeviceKind, String)],
    last: &SendRecord,
    count: usize,
) -> (String, Option<String>, &'static str) {
    let labels: Vec<String> = senders
        .iter()
        .map(|(kind, name)| device_label(*kind, name))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    let from = if labels.len() == 1 {
        labels[0].clone()
    } else {
        "Your Devices".to_owned()
    };
    let title = if count == 1 {
        format!("Tab from {from}")
    } else {
        format!("{} from {from}", plural(count, "Tab"))
    };
    let message = match count {
        1 if last.t.is_empty() => sent_tab_site(&last.u),
        1 => Some(last.t.clone()),
        _ => None,
    };
    let icon = match (labels.len(), senders.last()) {
        (1, Some((kind, name))) => device_symbol(*kind, name),
        _ => "macbook.and.iphone",
    };
    (title, message, icon)
}

type Opened<'a> = (WindowId, TabId, &'a SendRecord, DeviceKind, String);

#[derive(Clone, Default)]
struct SentTabAnchors {
    deferred_keys: HashSet<String>,
    opened_by_window: std::collections::HashMap<WindowId, Vec<TabId>>,
}

impl SentTabAnchors {
    fn clear(&mut self) {
        self.deferred_keys.clear();
        self.opened_by_window.clear();
    }
}

fn sent_tab_anchor_slot(profile: &ProfileId) -> String {
    format!("sent_tab_anchors:{profile}")
}

pub fn deliver_sent_tabs(
    cx: &CycleContext,
    profile: &ProfileId,
    arrived: &[(String, SendRecord)],
) -> Option<Vec<String>> {
    if cx.host.quitting() || !cx.host.state().profiles.contains_key(profile) {
        return None;
    }
    let devices: std::collections::HashMap<String, Value> = cx
        .app_records
        .iter()
        .filter(|(k, r)| k.starts_with(DEVICE) && !r.v.is_null())
        .map(|(k, r)| (k[DEVICE.len()..].to_owned(), r.v.clone()))
        .collect();
    let mut delivered: Vec<String> = Vec::new();
    let mut opened: Vec<Opened> = Vec::new();
    let anchor_slot = sent_tab_anchor_slot(profile);
    let mut opened_by_window: std::collections::HashMap<WindowId, Vec<TabId>> = {
        let mut memory = cx.memory.lock();
        let saved = memory.slot::<SentTabAnchors>(&anchor_slot);
        if arrived
            .iter()
            .any(|(key, _)| saved.deferred_keys.contains(key))
        {
            saved.opened_by_window.clone()
        } else {
            std::collections::HashMap::new()
        }
    };
    let mut blocked_at: Option<usize> = None;
    for (idx, (key, send)) in arrived.iter().enumerate() {
        let end = send.u.find(['?', '#']).unwrap_or(send.u.len());
        let mut address = send.u[..end].replace('\\', "/");
        address.push_str(&send.u[end..]);
        let state = cx.host.state();
        let sender = devices.get(&send.from);
        let name = sender
            .and_then(|s| s.get("n"))
            .and_then(Value::as_str)
            .filter(|n| !n.is_empty())
            .unwrap_or("Unknown Device")
            .to_owned();
        let outcome = match front_window_showing(&state, profile) {
            Some(window) => {
                let after = opened_by_window.get(&window).and_then(|chain| {
                    let w = state.windows.get(&window)?;
                    chain
                        .iter()
                        .rev()
                        .find(|id| {
                            w.tab_ids.contains(id)
                                && !state.in_pinned_container(id.as_str())
                                && state
                                    .tabs
                                    .get(*id)
                                    .is_some_and(|t| &t.profile_id == profile)
                        })
                        .cloned()
                });
                cx.host
                    .dispatch(Action::NewTab {
                        window: window.clone(),
                        tab: NewTab {
                            url: Some(address),
                            profile: Some(profile.clone()),
                            background: true,
                            after,
                            ..NewTab::default()
                        },
                    })
                    .map(|o| o.tab.map(|t| (window, t)))
            }
            None => cx
                .host
                .dispatch(Action::OpenWindow {
                    kind: WindowKind::Main,
                    profile: Some(profile.clone()),
                    url: Some(address),
                    frame: None,
                })
                .map(|o| {
                    let window = o.window?;
                    let tab = o.tab.or_else(|| {
                        cx.host
                            .state()
                            .windows
                            .get(&window)
                            .and_then(|w| w.active_tab_ids.get(profile).cloned())
                    })?;
                    Some((window, tab))
                }),
        };
        match outcome {
            Ok(Some((window, tab))) => {
                delivered.push(key.clone());
                opened_by_window
                    .entry(window.clone())
                    .or_default()
                    .push(tab.clone());
                opened.push((window, tab, send, summary::device_kind_of(sender), name));
            }
            Ok(None) => {
                delivered.push(key.clone());
            }
            Err(_) => {
                blocked_at = Some(idx);
                break;
            }
        }
    }
    {
        let mut memory = cx.memory.lock();
        let saved = memory.slot::<SentTabAnchors>(&anchor_slot);
        match blocked_at {
            Some(idx) => {
                saved.deferred_keys = arrived[idx..].iter().map(|(k, _)| k.clone()).collect();
                saved.opened_by_window = opened_by_window;
            }
            None => saved.clear(),
        }
    }
    let mut by_window: IndexMap<WindowId, Vec<&Opened>> = IndexMap::new();
    for entry in &opened {
        by_window.entry(entry.0.clone()).or_default().push(entry);
    }
    let now = state::store::now_ms();
    for (window, tabs) in by_window {
        let Some(last) = tabs.last() else { continue };
        let senders: Vec<(DeviceKind, String)> = tabs.iter().map(|t| (t.3, t.4.clone())).collect();
        let (title, message, icon) = received_toast_text(&senders, last.2, tabs.len());
        let text = match message {
            Some(message) => format!("{title}\n{message}"),
            None => title,
        };
        let toast = Toast {
            id: state::windows::next_toast_id(),
            kind: ToastKind::Info,
            message: text,
            action: Some(format!("{SHOW_TAB_ACTION}{}", last.1)),
            icon: Some(icon.to_owned()),
            created_at: now,
            expires_at: Some(now + state::windows::TOAST_ACTION_MS),
        };
        let _ = cx.host.dispatch(Action::PushToast { window, toast });
    }
    Some(delivered)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sends_and_toasts_read_like_the_old_app() {
        assert!(sendable_url("https://example.com"));
        assert!(!sendable_url("https:// x"));
        assert!(!sendable_url("file:///etc"));
        assert!(!sendable_url("https://\u{feff}bom.example/"));
        assert!(!sendable_url("HTTP://\u{a0}x.example/"));
        assert!(!sendable_url("https://"));
        assert!(sendable_url("HTTPS://Example.com/a b"));
        assert!(sendable_url(&format!(
            "https://e.example/{}",
            "é".repeat(4000)
        )));
        assert!(!sendable_url(&format!(
            "https://e.example/{}",
            "a".repeat(8192)
        )));
        let send = SendRecord {
            u: "https://www.example.com/a".into(),
            t: String::new(),
            to: "A".into(),
            from: "B".into(),
            at: 1,
        };
        assert_eq!(send_record(Some(&send.to_value())), Some(send.clone()));
        assert_eq!(
            received_toast_text(&[(DeviceKind::Phone, "x".into())], &send, 1),
            (
                "Tab from iPhone".into(),
                Some("example.com".into()),
                "iphone"
            )
        );
        let two = [
            (DeviceKind::Phone, "x".into()),
            (DeviceKind::Mac, "Ann’s MacBook Air".into()),
        ];
        assert_eq!(
            received_toast_text(&two, &send, 2),
            (
                "2 Tabs from Your Devices".into(),
                None,
                "macbook.and.iphone"
            )
        );
    }

    fn phone_send(url: &str, to: &str, at: i64) -> SendRecord {
        SendRecord {
            u: url.into(),
            t: String::new(),
            to: to.into(),
            from: "phone".into(),
            at,
        }
    }

    fn sent_to_mac(visible: &mut IndexMap<String, Value>, key: &str, url: &str, at: i64) {
        visible.insert(key.into(), phone_send(url, "mac-a", at).to_value());
    }

    fn mac_window(
        position: Option<state::settings::NewTabPosition>,
        url: &str,
    ) -> (CycleContext, ProfileId, WindowId) {
        let mut state = BrowserState::from_session(Default::default(), 1);
        if let Some(position) = position {
            std::sync::Arc::make_mut(&mut state.settings).new_tab_position = position;
        }
        let profile = state.last_active_profile();
        let (cx, _) = super::super::data_engine::fake::context(state, "mac-a");
        let win = cx
            .host
            .dispatch(Action::OpenWindow {
                kind: WindowKind::Main,
                profile: Some(profile.clone()),
                url: Some(url.into()),
                frame: None,
            })
            .expect("window")
            .window
            .expect("window id");
        (cx, profile, win)
    }

    fn open_tab(cx: &CycleContext, win: &WindowId, tab: NewTab) -> TabId {
        cx.host
            .dispatch(Action::NewTab {
                window: win.clone(),
                tab,
            })
            .expect("new tab")
            .tab
            .expect("new tab id")
    }

    fn window_urls(cx: &CycleContext, win: &WindowId) -> Vec<String> {
        let snap = cx.host.state();
        snap.windows[win]
            .tab_ids
            .iter()
            .map(|id| snap.tabs[id].url.clone())
            .collect()
    }

    fn apply_at(
        adapter: &mut SentTabsAdapter,
        visible: &IndexMap<String, Value>,
        changed: &IndexSet<String>,
        now: i64,
    ) -> bool {
        let scope = state::sync_engine::ScopeState::default();
        adapter.apply(
            visible,
            changed,
            &ApplyRecords::new(&scope, now, 0, false, &|| false),
        )
    }

    fn key_set<const N: usize>(keys: [&String; N]) -> IndexSet<String> {
        keys.into_iter().cloned().collect()
    }

    #[test]
    fn a_page_that_keeps_changing_its_title_does_not_make_every_sync_write() {
        use crate::adapters::tests_support::{MemoryTransport, run_cycle_with_clock};
        use state::actions::PageUpdate;
        let (cx, profile, win) = mac_window(None, "https://chat.example/");
        let tab = cx.host.state().windows[&win].tab_ids[0].clone();
        let shows = |page: &str, title: &str| {
            let update = PageUpdate {
                url: Some(format!("https://chat.example/{page}")),
                title: Some(title.to_owned()),
                ..PageUpdate::default()
            };
            let tab = tab.clone();
            cx.host
                .dispatch(Action::UpdatePage { tab, update })
                .expect("the page changes");
        };
        let folder = MemoryTransport::default();
        let mut scope = state::sync_engine::ScopeState {
            joined: true,
            ..Default::default()
        };
        let mut sent_after = |seconds: i64| {
            let now = 1_790_000_000_000 + seconds * 1000;
            let tabs = DeviceTabsAdapter::new(&cx, &profile, false);
            let list: Vec<Box<dyn Adapter>> = vec![Box::new(tabs)];
            run_cycle_with_clock(&folder, "p:x", &mut scope, "mac-a", list, &move || now);
            let ops = folder.all_ops().into_iter();
            ops.filter(|(key, _)| key == "tabs:mac-a")
                .map(|(_, list)| list["tabs"][0]["t"].as_str().unwrap_or("?").to_owned())
                .collect::<Vec<_>>()
        };
        for n in 0..40 {
            shows("", &format!("{n} new"));
            let sent = sent_after(n * 15);
            let expected = ["0 new", "1 new"];
            assert_eq!(sent, expected[..sent.len().min(2)], "sync {n}");
            assert_eq!(sent.len(), if n == 0 { 1 } else { 2 }, "sync {n}");
        }
        assert_eq!(sent_after(614).len(), 2);
        assert_eq!(sent_after(615)[2..], ["39 new"], "nothing else changed");
        shows("", "resting");
        assert_eq!(sent_after(616).len(), 3);
        shows("other", "Loading");
        assert_eq!(sent_after(617)[3..], ["Loading"]);
        shows("other", "Other");
        assert_eq!(sent_after(618)[4..], ["Other"]);
    }

    #[test]
    fn deliver_sent_tabs_preserves_batch_order_across_positions() {
        use state::settings::NewTabPosition;
        for (label, position, setup) in [
            ("top", NewTabPosition::Top, "plain"),
            ("next-group", NewTabPosition::NextToCurrent, "group"),
            ("next-split", NewTabPosition::NextToCurrent, "split"),
            ("bottom", NewTabPosition::Bottom, "plain"),
        ] {
            let (cx, profile, win) = mac_window(Some(position), "https://existing-a.example/");
            let existing_a = cx.host.state().windows[&win].tab_ids[0].clone();
            let existing_b = open_tab(
                &cx,
                &win,
                NewTab {
                    url: Some("https://existing-b.example/".into()),
                    profile: Some(profile.clone()),
                    ..NewTab::default()
                },
            );
            match setup {
                "group" => {
                    let _ = cx.host.dispatch(Action::GroupTabs {
                        tabs: vec![existing_a.clone(), existing_b],
                        name: "G".into(),
                        pinned: false,
                    });
                    let _ = cx.host.dispatch(Action::ActivateTab { tab: existing_a });
                }
                "split" => {
                    let _ = cx.host.dispatch(Action::SplitTabs {
                        tabs: vec![existing_a.clone(), existing_b],
                        orientation: state::model::Orientation::Horizontal,
                    });
                    let _ = cx.host.dispatch(Action::ActivateTab { tab: existing_a });
                }
                _ => {}
            }
            let arrived: Vec<(String, SendRecord)> = [
                "https://one.example/",
                "https://two.example/",
                "https://three.example/",
            ]
            .into_iter()
            .enumerate()
            .map(|(i, url)| (format!("s-{i}"), phone_send(url, "mac-a", 100 + i as i64)))
            .collect();
            assert_eq!(
                deliver_sent_tabs(&cx, &profile, &arrived),
                Some(vec!["s-0".into(), "s-1".into(), "s-2".into()]),
                "case={label}"
            );
            let received_urls: Vec<String> = window_urls(&cx, &win)
                .into_iter()
                .filter(|u| !u.starts_with("https://existing-"))
                .collect();
            assert_eq!(
                received_urls,
                vec![
                    "https://one.example/",
                    "https://two.example/",
                    "https://three.example/",
                ],
                "case={label}"
            );
        }
    }

    #[test]
    fn new_tab_after_tracks_moved_anchor_live_at_dispatch() {
        let (cx, profile, win) = mac_window(
            Some(state::settings::NewTabPosition::Top),
            "https://e1.example/",
        );
        let e1 = cx.host.state().windows[&win].tab_ids[0].clone();
        let e2 = open_tab(
            &cx,
            &win,
            NewTab {
                url: Some("https://e2.example/".into()),
                profile: Some(profile.clone()),
                after: Some(e1.clone()),
                ..NewTab::default()
            },
        );
        let first = open_tab(
            &cx,
            &win,
            NewTab {
                url: Some("https://first.example/".into()),
                profile: Some(profile.clone()),
                background: true,
                ..NewTab::default()
            },
        );
        cx.host
            .dispatch(Action::ArrangeTabs {
                window: win.clone(),
                tabs: vec![e1, e2, first.clone()],
                moved: vec![first.clone()],
            })
            .expect("move first to end");
        cx.host
            .dispatch(Action::NewTab {
                window: win.clone(),
                tab: NewTab {
                    url: Some("https://second.example/".into()),
                    profile: Some(profile),
                    background: true,
                    after: Some(first),
                    ..NewTab::default()
                },
            })
            .expect("second");
        assert_eq!(
            window_urls(&cx, &win),
            vec![
                "https://e1.example/",
                "https://e2.example/",
                "https://first.example/",
                "https://second.example/",
            ]
        );
    }

    #[test]
    fn sent_tabs_apply_keeps_failed_send_unreceived_and_preserves_fifo_order_on_retry() {
        use std::sync::atomic::Ordering;

        let (cx, profile, win) = mac_window(None, "https://existing.example/");
        let key1 = format!("{SEND}one");
        let key2 = format!("{SEND}two");
        let mut visible = IndexMap::new();
        sent_to_mac(&mut visible, &key1, "https://one.example/", 100);
        sent_to_mac(&mut visible, &key2, "https://two.example/", 200);
        let changed = key_set([&key1, &key2]);
        let mut adapter = SentTabsAdapter::new(&cx, &profile);

        cx.host.unanswered.store(1, Ordering::Release);
        assert!(
            !apply_at(&mut adapter, &visible, &changed, 1000),
            "failed first send must stop later sends and return false for retry"
        );
        let (_, received_after_first) = ledger_of(&cx.doc.lock(), &adapter.scope);
        assert!(
            !received_after_first.contains_key(&key1),
            "failed send must stay unreceived"
        );
        assert!(
            !received_after_first.contains_key(&key2),
            "later send must not overtake failed earlier send"
        );

        assert!(
            apply_at(&mut adapter, &visible, &changed, 2000),
            "retry must succeed once the host answers"
        );
        let (_, received_after_retry) = ledger_of(&cx.doc.lock(), &adapter.scope);
        assert!(received_after_retry.contains_key(&key1));
        assert!(received_after_retry.contains_key(&key2));
        assert_eq!(
            window_urls(&cx, &win),
            vec![
                "https://existing.example/",
                "https://one.example/",
                "https://two.example/",
            ]
        );
    }

    #[test]
    fn an_untitled_sent_tab_names_the_site_it_opens() {
        let pdf = format!("https://e.example/{}.pdf", "é".repeat(4000));
        for (url, site, address) in [
            (
                "https://evil.example/",
                "evil.example",
                "https://evil.example/",
            ),
            (
                "https://github.com:x@evil.example/",
                "evil.example",
                "https://github.com:x@evil.example/",
            ),
            (
                "https://github.com@evil.example/",
                "evil.example",
                "https://github.com@evil.example/",
            ),
            (
                r"https://evil.example\@github.com/",
                "evil.example",
                "https://evil.example/@github.com/",
            ),
            (
                r"https://www.example.com\a?x=\y#\z",
                "example.com",
                r"https://www.example.com/a?x=\y#\z",
            ),
            ("https://www./", "www.", "https://www./"),
            ("https://www.:3000/", "www.:3000", "https://www.:3000/"),
            ("https://[::1]:8080/", "[::1]:8080", "https://[::1]:8080/"),
            (&pdf, "e.example", &pdf),
        ] {
            let (cx, profile, win) = mac_window(None, "https://existing.example/");
            let key = format!("{SEND}untitled");
            let mut visible = IndexMap::new();
            sent_to_mac(&mut visible, &key, url, 100);
            let mut adapter = SentTabsAdapter::new(&cx, &profile);
            assert!(apply_at(&mut adapter, &visible, &key_set([&key]), 1000));
            let toasts = &cx.host.state().windows[&win].chrome.toasts;
            assert_eq!(
                toasts.back().and_then(|toast| toast.message.lines().nth(1)),
                Some(site),
                "{url}"
            );
            assert_eq!(
                window_urls(&cx, &win),
                vec!["https://existing.example/", address],
                "{url}"
            );
        }
    }

    #[test]
    fn sent_tabs_apply_marks_rule_cancelled_send_received() {
        use std::sync::atomic::Ordering;

        let (cx, profile, win) = mac_window(None, "https://existing.example/");
        let key1 = format!("{SEND}cancelled");
        let key2 = format!("{SEND}allowed");
        let mut visible = IndexMap::new();
        sent_to_mac(&mut visible, &key1, "https://blocked.example/", 100);
        sent_to_mac(&mut visible, &key2, "https://allowed.example/", 200);
        let mut adapter = SentTabsAdapter::new(&cx, &profile);
        cx.host.empty_outcome.store(1, Ordering::Release);
        assert!(
            apply_at(&mut adapter, &visible, &key_set([&key1, &key2]), 1000),
            "rule-cancelled send returns Ok(Outcome::default()) and must complete without retry"
        );
        let (_, received) = ledger_of(&cx.doc.lock(), &adapter.scope);
        assert!(received.contains_key(&key1));
        assert!(received.contains_key(&key2));
        assert_eq!(
            window_urls(&cx, &win),
            vec!["https://existing.example/", "https://allowed.example/"]
        );
    }

    #[test]
    fn sent_tabs_partial_retry_under_top_keeps_anchor_after_first_tab() {
        use std::sync::atomic::Ordering;

        let (cx, profile, win) = mac_window(
            Some(state::settings::NewTabPosition::Top),
            "https://existing.example/",
        );
        let key_a = format!("{SEND}a");
        let key_b = format!("{SEND}b");
        let key_c = format!("{SEND}c");
        let mut visible = IndexMap::new();
        sent_to_mac(&mut visible, &key_a, "https://a.example/", 100);
        sent_to_mac(&mut visible, &key_b, "https://b.example/", 200);
        sent_to_mac(&mut visible, &key_c, "https://c.example/", 300);
        let changed = key_set([&key_a, &key_b, &key_c]);
        let mut adapter = SentTabsAdapter::new(&cx, &profile);

        cx.host.fail_on_call.store(2, Ordering::Release);
        assert!(
            !apply_at(&mut adapter, &visible, &changed, 1000),
            "batch failing on B must return false for retry"
        );
        let (_, received_first) = ledger_of(&cx.doc.lock(), &adapter.scope);
        assert!(received_first.contains_key(&key_a));
        assert!(!received_first.contains_key(&key_b));
        assert!(!received_first.contains_key(&key_c));

        assert!(
            apply_at(&mut adapter, &visible, &changed, 2000),
            "retry must deliver B and C after A"
        );
        assert_eq!(
            window_urls(&cx, &win),
            vec![
                "https://a.example/",
                "https://b.example/",
                "https://c.example/",
                "https://existing.example/",
            ]
        );

        let key_d = format!("{SEND}d");
        sent_to_mac(&mut visible, &key_d, "https://d.example/", 400);
        assert!(apply_at(&mut adapter, &visible, &key_set([&key_d]), 3000));
        assert_eq!(
            window_urls(&cx, &win),
            vec![
                "https://d.example/",
                "https://a.example/",
                "https://b.example/",
                "https://c.example/",
                "https://existing.example/",
            ]
        );
    }

    #[test]
    fn sent_tabs_retry_clears_expired_anchor_and_falls_back_through_opened_chain() {
        use std::sync::atomic::Ordering;

        let (cx, profile, win) = mac_window(
            Some(state::settings::NewTabPosition::Top),
            "https://existing.example/",
        );
        let mut adapter = SentTabsAdapter::new(&cx, &profile);

        let key_a = format!("{SEND}chain-a");
        let key_b = format!("{SEND}chain-b");
        let key_c = format!("{SEND}chain-c");
        let mut visible = IndexMap::new();
        sent_to_mac(&mut visible, &key_a, "https://a.example/", 100);
        sent_to_mac(&mut visible, &key_b, "https://b.example/", 200);
        sent_to_mac(&mut visible, &key_c, "https://c.example/", 300);
        let changed = key_set([&key_a, &key_b, &key_c]);
        cx.host.fail_on_call.store(3, Ordering::Release);
        assert!(!apply_at(&mut adapter, &visible, &changed, 1000));
        let tab_b = cx
            .host
            .state()
            .tabs
            .values()
            .find(|t| t.url == "https://b.example/")
            .map(|t| t.id.clone())
            .expect("tab b");
        cx.host
            .dispatch(Action::CloseTabs {
                tabs: vec![tab_b],
                last_closes_window: false,
            })
            .expect("close b");
        assert!(apply_at(&mut adapter, &visible, &changed, 2000));
        assert_eq!(
            window_urls(&cx, &win),
            vec![
                "https://a.example/",
                "https://c.example/",
                "https://existing.example/",
            ],
            "closing B before retry must fall back to A in the saved anchor chain"
        );

        let key_d = format!("{SEND}exp-d");
        let key_e = format!("{SEND}exp-e");
        sent_to_mac(&mut visible, &key_d, "https://d.example/", 400);
        sent_to_mac(&mut visible, &key_e, "https://e.example/", 500);
        cx.host.fail_on_call.store(2, Ordering::Release);
        assert!(!apply_at(
            &mut adapter,
            &visible,
            &key_set([&key_d, &key_e]),
            3000
        ));
        visible.shift_remove(&key_e);
        assert!(apply_at(&mut adapter, &visible, &IndexSet::new(), 4000));
        let key_f = format!("{SEND}fresh-f");
        sent_to_mac(&mut visible, &key_f, "https://f.example/", 600);
        assert!(apply_at(&mut adapter, &visible, &key_set([&key_f]), 5000));
        assert_eq!(
            window_urls(&cx, &win),
            vec![
                "https://f.example/",
                "https://d.example/",
                "https://a.example/",
                "https://c.example/",
                "https://existing.example/",
            ],
            "once failed send E expires, unrelated send F must open at Top instead of below D"
        );
    }

    #[test]
    fn sent_tabs_apply_unrelated_device_update_keeps_retry_anchor_for_pending_send() {
        use std::sync::atomic::Ordering;

        let (cx, profile, win) = mac_window(
            Some(state::settings::NewTabPosition::Top),
            "https://existing.example/",
        );
        let mut adapter = SentTabsAdapter::new(&cx, &profile);

        let key_a = format!("{SEND}pend-a");
        let key_b = format!("{SEND}pend-b");
        let key_other = format!("{SEND}other-device");
        let mut visible = IndexMap::new();
        sent_to_mac(&mut visible, &key_a, "https://a.example/", 100);
        sent_to_mac(&mut visible, &key_b, "https://b.example/", 200);
        cx.host.fail_on_call.store(2, Ordering::Release);
        assert!(!apply_at(
            &mut adapter,
            &visible,
            &key_set([&key_a, &key_b]),
            1000
        ));

        visible.insert(
            key_other.clone(),
            phone_send("https://other.example/", "mac-b", 300).to_value(),
        );
        assert!(apply_at(
            &mut adapter,
            &visible,
            &key_set([&key_other]),
            2000
        ));

        assert!(apply_at(&mut adapter, &visible, &key_set([&key_b]), 3000));
        assert_eq!(
            window_urls(&cx, &win),
            vec![
                "https://a.example/",
                "https://b.example/",
                "https://existing.example/",
            ],
            "unrelated sync update for another device must not clear A's anchor while B is still pending"
        );
    }
}
