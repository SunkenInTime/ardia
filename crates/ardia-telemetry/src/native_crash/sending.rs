use std::path::Path;

use serde_json::{Map, Value, json};

use super::runs::Runs;
use super::window::Window;
use crate::choice::{CRASH_CURSOR, crashes_count_from};
use crate::consent::still_valid;

use super::dump_scan::event_id;
use super::{
    CaptureOptions, Client, Consent, Owner, Report, layout, now_ms, properties, read_since,
};

pub fn report_new(
    client: &Client,
    owner: &Owner,
    dir: &Path,
    consent: Option<&Consent>,
    context: &dyn Fn(&Report) -> Map<String, Value>,
) -> usize {
    let Some(window) = sending_window(client) else {
        return 0;
    };
    let since = window.written_after as f64;
    let mut reports = read_since(dir, window, owner, &Runs::of(client.data_dir()));
    layout::restore(client, &mut reports, consent);
    let epoch = consent.map(Consent::epoch).unwrap_or_default();
    let outgoing: Vec<Outgoing> = reports
        .iter()
        .map(|report| Outgoing {
            report,
            uuid: Some(event_id(
                epoch,
                dir,
                report.file_time as i64,
                &report.file_name,
            )),
        })
        .collect();
    let sent = send(client, &outgoing, consent, context);
    let (settled, refused) = reports.split_at(sent.settled);
    let latest = settled.iter().map(|r| r.file_time).fold(since, f64::max);
    let latest = refused
        .first()
        .map_or(latest, |report| latest.min(report.file_time - 1.0));
    let floor = client.saved_number(CRASH_CURSOR).unwrap_or(0) as f64;
    if latest > floor {
        client.save_after_queued_events(Map::from_iter([(
            CRASH_CURSOR.to_owned(),
            json!(latest as i64),
        )]));
    }
    sent.accepted
}

pub(super) fn sending_window(client: &Client) -> Option<Window> {
    let mut window = None;
    client.save_from(|saved| {
        window = Window::read(|field| saved.number(field));
        window.is_none().then(|| crashes_count_from(now_ms()))
    });
    window
}

pub(super) struct Outgoing<'a> {
    pub report: &'a Report,
    pub uuid: Option<String>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Sent {
    pub accepted: usize,
    pub settled: usize,
}

pub(super) fn send(
    client: &Client,
    reports: &[Outgoing],
    consent: Option<&Consent>,
    context: &dyn Fn(&Report) -> Map<String, Value>,
) -> Sent {
    let now = now_ms();
    let mut sent = Sent::default();
    for Outgoing { report, uuid } in reports {
        if consent.is_some() && !still_valid(consent) {
            break;
        }
        let (mut props, raw) = properties(report, now);
        props.extend(context(report));
        let accepted = client.capture(
            "$exception",
            &props,
            consent,
            CaptureOptions {
                urgent: true,
                persist: true,
                raw: Some(raw),
                uuid: uuid.clone(),
                ..CaptureOptions::default()
            },
        );
        if accepted {
            sent.accepted += 1;
        } else if consent.is_some() {
            break;
        }
        sent.settled += 1;
    }
    sent
}

#[cfg(test)]
#[path = "sending/tests.rs"]
mod tests;
