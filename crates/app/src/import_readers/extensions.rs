use std::collections::HashSet;

pub use import_readers::extensions::*;

pub struct ExtensionGroup {
    pub profile_id: state::ProfileId,
    pub profile_name: String,
    pub list: Vec<ImportedExtension>,
}

pub fn plan_listing(
    source_name: &str,
    groups: &[ExtensionGroup],
    installed_in: impl Fn(&state::ProfileId) -> HashSet<String>,
) -> Option<ui::host_data::ExtensionListing> {
    use ui::host_data::{
        ExtensionListing, ExtensionTarget, LeftOutExtension, LeftOutReason, ListedExtension,
    };
    let mut targets: Vec<ExtensionTarget> = Vec::new();
    let mut left_out: Vec<LeftOutExtension> = Vec::new();
    let mut leave = |name: &str, reason: LeftOutReason| {
        if !left_out
            .iter()
            .any(|e| e.name == name && e.reason == reason)
        {
            left_out.push(LeftOutExtension {
                name: name.to_owned(),
                reason,
            });
        }
    };
    for group in groups {
        let installed = installed_in(&group.profile_id);
        let at = match targets
            .iter()
            .position(|t| t.profile_id == group.profile_id)
        {
            Some(at) => at,
            None => {
                targets.push(ExtensionTarget {
                    profile_id: group.profile_id.clone(),
                    profile_name: group.profile_name.clone(),
                    extensions: Vec::new(),
                });
                targets.len() - 1
            }
        };
        for extension in &group.list {
            let reason = match extension.skip {
                Some(Skip::ManifestV2) => Some(LeftOutReason::ManifestV2),
                Some(Skip::Unpacked) => Some(LeftOutReason::Unpacked),
                Some(Skip::Policy) => Some(LeftOutReason::Policy),
                Some(Skip::External) => Some(LeftOutReason::External),
                Some(Skip::NotWebStore) => Some(LeftOutReason::NotWebStore),
                None if !is_extension_id(&extension.id) => Some(LeftOutReason::NotWebStore),
                None if installed.contains(&extension.id) => Some(LeftOutReason::Installed),
                None => None,
            };
            match reason {
                Some(reason) => leave(&extension.name, reason),
                None => {
                    let target = &mut targets[at];
                    if !target.extensions.iter().any(|e| e.id == extension.id) {
                        target.extensions.push(ListedExtension {
                            id: extension.id.clone(),
                            name: extension.name.clone(),
                            web_store_url: format!("{WEB_STORE_DETAIL}{}", extension.id),
                            off_in_source: !extension.enabled,
                            pinned_in_source: extension.pinned_index.is_some(),
                        });
                    }
                }
            }
        }
    }
    let targets: Vec<ExtensionTarget> = targets
        .into_iter()
        .filter(|t| !t.extensions.is_empty())
        .map(|mut t| {
            t.extensions.sort_by_key(|e| e.name.to_lowercase());
            t
        })
        .collect();
    if targets.is_empty() && left_out.is_empty() {
        return None;
    }
    Some(ExtensionListing {
        source_name: source_name.to_owned(),
        targets,
        left_out,
        store_opened: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import_readers::fixture;

    #[test]
    fn the_listing_offers_store_installs_and_says_why_others_are_left_out() {
        use ui::host_data::LeftOutReason;
        let profile = state::ProfileId::new("p1");
        let groups = vec![ExtensionGroup {
            profile_id: profile,
            profile_name: "Work".into(),
            list: list(&fixture("extensions/Mixed")),
        }];
        let installed = HashSet::from([list(&fixture("extensions/Mixed"))
            .iter()
            .find(|e| e.name == "Clip Saver")
            .unwrap()
            .id
            .clone()]);
        let listing = plan_listing("Chrome", &groups, |_| installed.clone()).unwrap();
        let names: Vec<&str> = listing.targets[0]
            .extensions
            .iter()
            .map(|e| e.name.as_str())
            .collect();
        assert!(names.contains(&"Tab Notes"));
        assert!(!names.contains(&"Clip Saver"));
        assert_eq!(listing.targets[0].profile_name, "Work");
        assert!(
            listing
                .left_out
                .iter()
                .any(|e| e.name == "Clip Saver" && e.reason == LeftOutReason::Installed)
        );
        assert!(
            listing
                .left_out
                .iter()
                .any(|e| e.name == "Dev Helper" && e.reason == LeftOutReason::Unpacked)
        );
        let notes = listing.targets[0]
            .extensions
            .iter()
            .find(|e| e.name == "Tab Notes")
            .unwrap();
        assert_eq!(
            ui::host_data::source_notes(notes, "Chrome"),
            "off and pinned in Chrome"
        );
        assert!(plan_listing("Chrome", &[], |_| HashSet::new()).is_none());
    }
}
