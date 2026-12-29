use super::{Sheet, call};
use crate::settings::SettingsWindowView;
use crate::settings::data::SettingsCall;
use ardia_state::extension_rules;
use gpui::Context;

pub(super) fn allow_subdomains(
    view: &mut SettingsWindowView,
    cx: &mut Context<SettingsWindowView>,
) {
    let Some(Sheet::AddSite {
        profile,
        id,
        saving: false,
        offer: Some(pattern),
        edits: asked,
        consent,
        sheet: asked_sheet,
        ..
    }) = view.sub.sheet.clone()
    else {
        return;
    };
    if let Some(Sheet::AddSite { saving, .. }) = view.sub.sheet.as_mut() {
        *saving = true;
    }
    call(
        view,
        SettingsCall::ConfigureExtension {
            profile,
            id,
            options: serde_json::json!({ "siteAccess": "specificSites", "grantSite": pattern }),
        },
        cx,
        move |view, result, _| {
            if result.is_ok() {
                ardia_telemetry::counts::add_for(consent.as_ref(), "extension_sites_added", 1);
                ardia_telemetry::counts::add_for(
                    consent.as_ref(),
                    "extension_sites_added_with_subdomains",
                    1,
                );
            } else {
                ardia_telemetry::counts::add_for(
                    consent.as_ref(),
                    "extension_site_change_failures",
                    1,
                );
            }
            let Some(Sheet::AddSite {
                error,
                saving,
                offer,
                edits,
                sheet,
                ..
            }) = view.sub.sheet.as_mut()
            else {
                return;
            };
            if *sheet != asked_sheet {
                return;
            }
            *saving = false;
            if *edits != asked {
                return;
            }
            match result {
                Ok(_) => {
                    view.sub.sheet = None;
                    view.sub.fields.clear();
                }
                Err(problem) => {
                    let said = extension_rules::engine_refusal(&problem);
                    *error = Some(if said == extension_rules::NOT_ASKED {
                        extension_rules::NOT_ASKED_WITH_SUBDOMAINS.to_owned()
                    } else if said.starts_with(extension_rules::COVERS_EVERY_SITE) {
                        extension_rules::TOO_WIDE.to_owned()
                    } else {
                        site_change_reason(&problem, GRANT_FAILED)
                    });
                    *offer = None;
                }
            }
        },
    );
    cx.notify();
}

pub const GRANT_FAILED: &str = "Ardia couldn't give the extension access to that site.";
pub const REVOKE_FAILED: &str = "Ardia couldn't take that site away from the extension.";

pub fn site_change_reason(problem: &str, fallback: &str) -> String {
    let trimmed = problem.trim();
    if trimmed.is_empty() {
        return fallback.to_owned();
    }
    format!("{}.", trimmed.strip_suffix('.').unwrap_or(trimmed))
}
