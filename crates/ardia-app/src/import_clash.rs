use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use ardia_state::platform::PlatformProfile;
use ardia_state::{BrowserState, ProfileId, WindowId};
use ardia_ui::host_data::ImportPlan;
use futures::channel::oneshot;

use crate::coordinator::AppCoordinator;
use crate::import_run::ReadProfile;

pub const CLASH_TITLE: &str = "Import as new profile?";
pub const CLASH_MESSAGE: &str = "Import this data as a new profile to avoid data loss. If you replace a profile, your passwords, cookies, and payment info will be replaced, while your bookmarks and history will be combined.";
pub const CLASH_NEW: &str = "Import as new profile";
pub const CLASH_REPLACE: &str = "Replace this profile";

thread_local! {
    static REPLACING: RefCell<HashMap<String, ProfileId>> = RefCell::new(HashMap::new());
}

fn key(name: &str) -> String {
    name.trim().to_lowercase()
}

fn other_profile_named(state: &BrowserState, name: &str, skipped: &ProfileId) -> Option<ProfileId> {
    let wanted = key(name);
    state
        .profile_order
        .iter()
        .filter(|id| *id != skipped)
        .find(|id| {
            state
                .profile(id.as_str())
                .is_some_and(|p| key(&p.name) == wanted)
        })
        .cloned()
}

fn space_name(name: &str) -> String {
    if name.trim().is_empty() {
        "Space".to_owned()
    } else {
        name.to_owned()
    }
}

pub fn destination_names(zen: bool, read: &[ReadProfile]) -> Vec<String> {
    let mut names = Vec::new();
    for profile in read {
        let mut placed = false;
        if let Some(Ok(spaces)) = &profile.spaces {
            let favorites = match &profile.favorites {
                Some(Ok(tabs)) => tabs.clone(),
                _ => Vec::new(),
            };
            let planned = crate::import_apply::plan_sidebar(
                zen,
                spaces.clone(),
                favorites,
                profile.separate_essentials,
                &profile.every_container,
            );
            names.extend(planned.spaces.iter().map(|p| space_name(&p.space.name)));
            placed = planned
                .spaces
                .iter()
                .any(|p| p.partition == planned.data_partition);
        }
        if !placed {
            names.push(space_name(&profile.name));
        }
        if let Some((spaces, primary)) = &profile.dia_spaces {
            let primary = primary
                .clone()
                .or_else(|| spaces.first().map(|s| s.id.clone()));
            names.extend(
                spaces
                    .iter()
                    .filter(|s| Some(&s.id) != primary.as_ref())
                    .map(|s| space_name(&s.name)),
            );
        }
    }
    names
}

pub fn clashes(
    state: &BrowserState,
    names: &[String],
    filled_first: &ProfileId,
) -> Vec<(String, ProfileId)> {
    let mut asked: Vec<(String, ProfileId)> = Vec::new();
    for name in names.iter().skip(1) {
        if asked.iter().any(|(seen, _)| key(seen) == key(name)) {
            continue;
        }
        if let Some(existing) = other_profile_named(state, name, filled_first) {
            asked.push((name.clone(), existing));
        }
    }
    asked
}

fn still_open(state: &BrowserState, target: ProfileId) -> ProfileId {
    if state.profile(target.as_str()).is_some() {
        target
    } else {
        state.last_active_profile()
    }
}

pub fn replacing(state: &BrowserState, name: &str) -> Option<ProfileId> {
    REPLACING
        .with(|r| r.borrow_mut().remove(&key(name)))
        .filter(|id| state.profile(id.as_str()).is_some())
}

fn applying_with<R>(chosen: HashMap<String, ProfileId>, run: impl FnOnce() -> R) -> R {
    let before = REPLACING.with(|r| r.replace(chosen));
    let out = run();
    REPLACING.with(|r| r.replace(before));
    out
}

const SHOWN_NAME_LENGTH: usize = 60;

fn shown_name(name: &str) -> String {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.chars().count() <= SHOWN_NAME_LENGTH {
        return name;
    }
    let mut short: String = name.chars().take(SHOWN_NAME_LENGTH - 1).collect();
    let trimmed = short.trim_end().len();
    short.truncate(trimmed);
    short.push('…');
    short
}

fn clash_message(name: &str, asked: usize, total: usize) -> String {
    let name = shown_name(name);
    let count = if total > 1 {
        format!("Profile {asked} of {total}: ")
    } else {
        String::new()
    };
    format!("{count}Ardia already has a profile named “{name}”. {CLASH_MESSAGE}")
}

const CONFIRM_REPLACES: bool = PlatformProfile::current()
    .capabilities
    .offers_the_safe_choice_as_cancel();

impl AppCoordinator {
    fn ask_import_destination(&self, message: String) -> oneshot::Receiver<bool> {
        let (confirm, cancel) = if CONFIRM_REPLACES {
            (CLASH_REPLACE, CLASH_NEW)
        } else {
            (CLASH_NEW, CLASH_REPLACE)
        };
        self.ask_in_window_unless_unshown(
            &WindowId::new(ardia_ui::host::SETTINGS_WINDOW_ID),
            ardia_ui::Confirmation {
                title: CLASH_TITLE.into(),
                message,
                confirm: confirm.into(),
                destructive: CONFIRM_REPLACES,
            },
            cancel,
            !CONFIRM_REPLACES,
        )
    }

    pub fn apply_import_after_asking(
        &self,
        run: u64,
        cancel: Arc<AtomicBool>,
        mut plan: ImportPlan,
        read: Result<Vec<ReadProfile>, String>,
        consent: Option<ardia_telemetry::Consent>,
    ) {
        let zen = crate::import::definition(&plan.source_id)
            .is_some_and(|d| d.sidebar == ardia_ui::host_data::ImportSidebar::Zen);
        let state = self.store().snapshot();
        let target = plan
            .target
            .clone()
            .unwrap_or_else(|| state.last_active_profile());
        plan.target = Some(target.clone());
        let asking = read
            .as_ref()
            .map(|read| clashes(&state, &destination_names(zen, read), &target))
            .unwrap_or_default();
        if asking.is_empty() {
            return self.apply_import(run, &cancel, plan, read, consent);
        }
        let me = self.weak();
        self.spawn(async move {
            let mut chosen = HashMap::new();
            let total = asking.len();
            for (index, (name, existing)) in asking.into_iter().enumerate() {
                if cancel.load(Ordering::Acquire) {
                    return;
                }
                let Some(app) = me.upgrade() else {
                    return;
                };
                let reply = app.ask_import_destination(clash_message(&name, index + 1, total));
                drop(app);
                let replace = reply.await == Ok(CONFIRM_REPLACES);
                if cancel.load(Ordering::Acquire) {
                    return;
                }
                ardia_telemetry::counts::add_for(
                    consent.as_ref(),
                    "import_profile_clashes_asked",
                    1,
                );
                if replace {
                    ardia_telemetry::counts::add_for(
                        consent.as_ref(),
                        "import_profiles_replaced",
                        1,
                    );
                    chosen.insert(key(&name), existing);
                }
            }
            let Some(app) = me.upgrade() else {
                return;
            };
            let target = still_open(&app.store().snapshot(), target);
            chosen.retain(|_, existing| *existing != target);
            plan.target = Some(target);
            applying_with(chosen, || {
                app.apply_import(run, &cancel, plan, read, consent)
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import_readers::SpaceSuggestion;

    fn read(name: &str) -> ReadProfile {
        ReadProfile {
            name: name.into(),
            ..ReadProfile::default()
        }
    }

    fn space(id: &str, name: &str) -> SpaceSuggestion {
        SpaceSuggestion {
            id: id.into(),
            name: name.into(),
            ..SpaceSuggestion::default()
        }
    }

    #[test]
    fn names_follow_the_order_destinations_are_made_in() {
        let mut arc = read("Arc");
        arc.spaces = Some(Ok(vec![space("a", "Home"), space("b", "")]));
        let mut dia = read("Dia");
        dia.dia_spaces = Some((
            vec![space("p", "Primary"), space("q", "Side")],
            Some("p".into()),
        ));
        assert_eq!(
            destination_names(false, &[arc, read("Person"), dia]),
            vec!["Home", "Space", "Person", "Dia", "Side"]
        );
    }

    #[test]
    fn each_question_names_its_profile_and_its_place() {
        let first = clash_message(" Work ", 1, 2);
        let second = clash_message("Home", 2, 2);
        assert!(first.starts_with("Profile 1 of 2: Ardia already has a profile named “Work”."));
        assert!(second.starts_with("Profile 2 of 2: Ardia already has a profile named “Home”."));
        assert!(first.ends_with(CLASH_MESSAGE));
        let only = clash_message("Work", 1, 1);
        assert!(only.starts_with("Ardia already has a profile named “Work”."));
        let long = shown_name(&"é".repeat(500));
        assert_eq!(long.chars().count(), SHOWN_NAME_LENGTH);
        assert!(long.ends_with('…'));
        assert_eq!(
            shown_name(&format!("{} extra", "a".repeat(58))),
            format!("{}…", "a".repeat(58))
        );
        assert_eq!(shown_name("Work\n\nReplace it"), "Work Replace it");
    }

    fn fresh_state() -> BrowserState {
        BrowserState::from_session(
            ardia_state::persistence::session::SessionData::fresh(
                ardia_state::persistence::session::LoadOptions::default(),
            ),
            1_795_000_000_000,
        )
    }

    #[test]
    fn only_later_destinations_with_a_taken_name_ask() {
        let state = fresh_state();
        let taken = state
            .profile(state.profile_order[0].as_str())
            .unwrap()
            .name
            .clone();
        let names = vec![
            taken.clone(),
            "Fresh".to_owned(),
            format!("  {} ", taken.to_uppercase()),
            taken,
        ];
        let asked = clashes(&state, &names, &ProfileId::new("elsewhere"));
        assert_eq!(asked.len(), 1, "{asked:?}");
        assert_eq!(asked[0].1, state.profile_order[0]);
    }

    #[test]
    fn the_profile_the_import_fills_first_is_never_offered_for_replacing() {
        let state = fresh_state();
        let starter = state.profile_order[0].clone();
        let taken = state.profile(starter.as_str()).unwrap().name.clone();
        let names = vec!["Work".to_owned(), taken];
        assert!(clashes(&state, &names, &starter).is_empty());
    }

    #[test]
    fn a_same_named_profile_behind_the_one_filled_first_is_still_offered() {
        let store = ardia_state::BrowserStore::in_memory(
            fresh_state(),
            ardia_state::ids::IdGen::with_launch("clash"),
        );
        let starter = store.snapshot().profile_order[0].clone();
        let taken = store
            .snapshot()
            .profile(starter.as_str())
            .unwrap()
            .name
            .clone();
        let imported = store
            .dispatch(ardia_state::Action::CreateProfile {
                name: taken.clone(),
                color: None,
                icon: None,
            })
            .unwrap()
            .profile
            .expect("a second profile");
        let names = vec!["Work".to_owned(), taken.clone()];
        assert_eq!(
            clashes(&store.snapshot(), &names, &starter),
            vec![(taken, imported)]
        );
    }

    #[test]
    fn a_replaced_profile_takes_in_one_destination_only() {
        let state = fresh_state();
        let starter = state.profile_order[0].clone();
        let chosen = HashMap::from([(key("Personal"), starter.clone())]);
        let found = applying_with(chosen, || {
            (
                replacing(&state, "Personal"),
                replacing(&state, " personal "),
            )
        });
        assert_eq!(found, (Some(starter), None));
    }
}
