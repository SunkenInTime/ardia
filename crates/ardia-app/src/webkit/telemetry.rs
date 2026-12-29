#[cfg(test)]
use ardia_state::model::PageEngine;
pub use ardia_webkit::telemetry::*;

#[cfg(test)]
mod tests {
    use ardia_telemetry::{Consent, SharingSource};
    use ardia_ui::UiHost;
    use serde_json::Value;

    use super::*;
    use crate::tab_lifecycle::tests::World;
    use crate::telemetry::test_client::{Started, start_beside};

    fn notifications(consent: Option<&Consent>) -> Value {
        take_for(consent)["webkit_notifications"].clone()
    }

    fn stop_sharing(other: &World, telemetry: &Started) {
        assert!(ardia_telemetry::consent_now().is_some(), "it shares first");
        other.app.set_sharing(false, SharingSource::Settings, None);
        telemetry
            .client
            .set_sharing(false, SharingSource::Settings, None);
        assert!(ardia_telemetry::consent_now().is_none(), "it stopped");
    }

    #[test]
    fn counts_need_consent_and_reset_when_taken() {
        let _started = crate::telemetry::test_client::start(true);
        let take = || take_for(ardia_telemetry::consent_now().as_ref());
        ardia_telemetry::counts::counting_under(None, || {
            note_site_move(SiteMoveOutcome::Moved, true);
            note_webkit_count("errorPageRetry");
            note_webkit_media_fault("media_error_decode", true, false);
        });
        note_site_move(SiteMoveOutcome::Moved, true);
        note_engine_swap(
            PageEngine::Webkit,
            EngineSwap {
                ms: 120.4,
                scroll: true,
                ..EngineSwap::default()
            },
        );
        note_engine_swap(
            PageEngine::Chromium,
            EngineSwap {
                ms: 300.0,
                ..EngineSwap::default()
            },
        );
        note_cookies_carried(PageEngine::Webkit, 4);
        note_webkit_count("errorPageRetry");
        note_webkit_count("blockerStrictBlocked");
        note_webkit_count("unknownName");
        note_protected_video_refusal(Some("licence"), true, false);
        note_webkit_media_fault("media_error_decode", true, false);
        note_webkit_media_fault("made_up", true, true);
        for status in KEY_STATUSES_ONLY_IN_DIAGNOSTICS {
            assert!(known_media_fault(status));
            note_webkit_media_fault(status, true, true);
        }
        let taken = take();
        assert_eq!(taken["engine_site_moves"], 1);
        assert_eq!(taken["engine_site_moves_opened_tabs"], 1);
        assert_eq!(taken["engine_switches"], 2);
        assert_eq!(taken["engine_switches_to_webkit"], 1);
        assert_eq!(taken["engine_switch_ms_total"], 420);
        assert_eq!(taken["engine_switch_ms_max"], 300);
        assert_eq!(taken["engine_switch_scroll_carried"], 1);
        assert_eq!(taken["engine_switch_cookies_to_webkit"], 4);
        assert_eq!(taken["webkit_error_page_retries"], 1);
        assert_eq!(taken["webkit_blocker_strict_blocks"], 1);
        assert_eq!(taken["drm_refusals_licence"], 1);
        assert_eq!(taken["webkit_fault_media_error_decode"], 1);
        assert_eq!(taken["webkit_faults_muted"], 1);
        assert!(!taken.contains_key("webkit_faults_blocker_active"));
        assert!(
            taken.keys().all(|field| !field.contains("key_status")),
            "key statuses stay on this computer"
        );
        assert_eq!(take()["engine_switches"], 0);
        assert_eq!(media_fault_reasons().len(), 42);
    }

    #[test]
    fn nothing_another_app_does_changes_what_this_one_counts() {
        type Act = fn(&World, &Started, Option<&Consent>);
        let acts: [(&str, Act); 4] = [
            ("offers WebKit with sharing off", |other, telemetry, _| {
                stop_sharing(other, telemetry);
                let _offering = crate::race_lab::offer_webkit();
                other.app.reconcile_webkit(&other.app.store().snapshot());
            }),
            ("turns sharing off", |other, telemetry, _| {
                stop_sharing(other, telemetry);
            }),
            ("takes its own counts", |_, _, _| {
                note_webkit_count("notification");
                let own = ardia_telemetry::consent_now();
                assert_eq!(notifications(own.as_ref()), 1);
            }),
            ("takes these counts", |_, _, theirs| {
                assert!(take_for(theirs).is_empty());
            }),
        ];
        let _started = crate::telemetry::test_client::start(true);
        let _scope = crate::control_scope::ControlScope::isolated();
        let world = World::new(1);
        let consent = ardia_telemetry::consent_now();
        assert!(consent.is_some());
        let mut changed = Vec::new();
        for (what, act) in acts {
            world.app.set_sharing(true, SharingSource::Settings, None);
            note_webkit_count("notification");
            let theirs = consent.clone();
            std::thread::spawn(move || {
                let telemetry = start_beside(true);
                let _control = crate::control_scope::ControlScope::isolated();
                assert_ne!(ardia_telemetry::consent_now(), theirs);
                act(&World::new(1), &telemetry, theirs.as_ref());
            })
            .join()
            .expect("the other app ran");
            note_webkit_count("notification");
            let counted = notifications(consent.as_ref());
            if counted != 2 {
                changed.push(format!("another app {what}: counted {counted} of 2"));
            }
        }
        assert!(changed.is_empty(), "{changed:#?}");
    }
}
