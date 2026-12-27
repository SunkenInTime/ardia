use std::path::{Path, PathBuf};
use std::time::Duration;

use ardia_engine::{BrowserEngine, EngineError, EngineProfileId};
use ardia_state::actions::{Action, ActionError, Outcome};
use ardia_state::profiles::ProfileDataToDelete;
use ardia_state::windows::ToastKind;
use ardia_state::{BrowserState, ProfileId};
use ardia_ui::settings::DeletedData;
use futures::channel::mpsc;
use futures::channel::oneshot::Receiver;
use futures::future::{LocalBoxFuture, join_all};
use futures::{FutureExt as _, StreamExt as _};

use super::folders::{container_folder, data_folder, is_linked_folder, same_folder_in};
use crate::coordinator::{AppCoordinator, ContainerData};
use crate::reconcile::{canonical_profile_folder, chromium_profile_folder};

pub(crate) const DELETE_PROFILE_DATA: &str = "ac_profile_data_delete";
const STORES_CHECKED_AFTER: Duration = Duration::from_secs(10);
const STORE_PAUSES: [Duration; 5] = [
    Duration::ZERO,
    Duration::from_millis(500),
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
];

pub(crate) struct DeletedProfile {
    pub note: ProfileDataToDelete,
    pub engine: Option<EngineProfileId>,
    pub containers: Vec<ContainerData>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum DataLeft {
    Nothing,
    StillOnDisk,
    UntilRestart,
    Unanswered,
    Refused,
}

type Removal = LocalBoxFuture<'static, DataLeft>;

impl DataLeft {
    fn after(problem: &EngineError) -> Self {
        log::warn!("the engine kept a deleted profile's data: {problem}");
        match problem {
            EngineError::NotLoaded(_) | EngineError::NotStarted | EngineError::Cancelled => {
                Self::Unanswered
            }
            _ => Self::Refused,
        }
    }

    fn message(self, name: &str) -> Option<(ToastKind, String)> {
        match self {
            Self::Nothing | Self::StillOnDisk => None,
            Self::UntilRestart | Self::Unanswered => Some((
                ToastKind::Info,
                format!("Some data of “{name}” will be deleted when you restart Ardia"),
            )),
            Self::Refused => Some((
                ToastKind::Error,
                format!("Ardia couldn't delete the data of “{name}”. It's still on this computer"),
            )),
        }
    }
}

pub(crate) struct ProfileFolder {
    pub name: String,
    pub engines: Vec<(String, EngineProfileId)>,
    pub shared: bool,
    pub deletes: DeletedData,
}

struct FolderUse {
    name: String,
    data: Option<PathBuf>,
    current_engine: Option<EngineProfileId>,
    orphaned: Vec<(String, EngineProfileId)>,
    others: Vec<(String, Option<EngineProfileId>)>,
    has_containers: bool,
    said_to_stay: bool,
}

impl FolderUse {
    fn compare_on_disk(self) -> ProfileFolder {
        let same = |a: &str, b: &str| same_folder_in(self.data.as_deref(), a, b);
        let current = self.current_engine.map(|id| (self.name.clone(), id));
        let mut engines = Vec::from_iter(current);
        for (folder, id) in self.orphaned {
            if same(&folder, &self.name) && engines.iter().all(|(_, known)| *known != id) {
                engines.push((folder, id));
            }
        }
        let shared = self.others.iter().any(|(folder, engine)| {
            same(folder, &self.name)
                || engines
                    .iter()
                    .any(|(opened, id)| *engine == Some(*id) || same(folder, opened))
        });
        ProfileFolder {
            deletes: DeletedData::decide(
                self.name == "Default",
                shared || self.said_to_stay,
                self.has_containers,
            ),
            engines,
            name: self.name,
            shared,
        }
    }
}

impl AppCoordinator {
    fn folder_use<'a>(
        &self,
        state: &BrowserState,
        name: String,
        current_engine: Option<EngineProfileId>,
        has_containers: bool,
        others: impl Iterator<Item = &'a ProfileId>,
    ) -> FolderUse {
        FolderUse {
            name,
            has_containers,
            said_to_stay: false,
            data: self
                .engine()
                .and_then(|engine| data_folder(engine.as_ref())),
            current_engine,
            others: others
                .map(|other| {
                    let folder = canonical_profile_folder(state, other);
                    (folder, self.engine_profile(other))
                })
                .collect(),
            orphaned: self
                .bridge
                .lock()
                .lifecycle
                .profiles
                .orphaned
                .iter()
                .map(|(folder, id)| (folder.clone(), *id))
                .collect(),
        }
    }

    fn listed_folder_use(&self, state: &BrowserState, profile: &ProfileId) -> FolderUse {
        self.folder_use(
            state,
            canonical_profile_folder(state, profile),
            self.engine_profile(profile),
            state
                .profiles
                .get(profile)
                .is_some_and(|profile| !profile.containers.is_empty()),
            state.profiles.keys().filter(|other| *other != profile),
        )
    }

    pub(crate) fn note_for_deleting(
        &self,
        state: &BrowserState,
        profile: &ProfileId,
    ) -> Option<ProfileDataToDelete> {
        let mut note = state.data_to_delete_with(profile)?;
        let folder = self.listed_folder_use(state, profile).compare_on_disk();
        note.whole_folder = folder.deletes == DeletedData::Everything;
        if folder.deletes == DeletedData::Nothing {
            note.containers.clear();
        }
        Some(note)
    }

    pub(crate) fn commit_action(&self, action: Action) -> Result<Outcome, ActionError> {
        let store = self.store();
        if let Action::DeleteProfile { profile } = &action
            && let Some(note) = self.note_for_deleting(&store.snapshot(), profile)
        {
            return store.delete_profile_noting(note);
        }
        store.dispatch(action)
    }

    #[cfg(test)]
    pub(crate) fn profile_folder(
        &self,
        state: &BrowserState,
        profile: &ProfileId,
    ) -> ProfileFolder {
        self.listed_folder_use(state, profile).compare_on_disk()
    }

    pub(crate) fn data_deleted_with(&self, profile: &ProfileId) -> Receiver<DeletedData> {
        let folder = self.listed_folder_use(&self.store().snapshot(), profile);
        let (answer, reply) = futures::channel::oneshot::channel();
        let started = crate::counted::thread_under(
            "ardia-profile-folder",
            crate::counted::token(),
            move || {
                let _ = answer.send(folder.compare_on_disk().deletes);
            },
        );
        if let Err(problem) = started {
            log::warn!("couldn't check a profile's folder: {problem}");
        }
        reply
    }

    pub(crate) fn finish_profile_deletions(&self) {
        let state = self.store().snapshot();
        if state.persisted.deletions_wait {
            log::warn!(
                "the profiles used in a locked run can't be read, so no deletion is finished"
            );
            return;
        }
        let notes = state.persisted.data_to_delete.iter();
        for note in notes.filter(|note| !note.chromium_done) {
            let folder = chromium_profile_folder(&note.data);
            let containers = note.containers.iter().map(|container| ContainerData {
                folder: folder.clone(),
                engine_profile: None,
                container: container.clone(),
                tabs: Vec::new(),
            });
            self.delete_saved_profile(DeletedProfile {
                containers: containers.collect(),
                engine: None,
                note: note.clone(),
            });
        }
    }

    pub(crate) fn delete_profile_once_saved(&self, deleted: DeletedProfile) {
        let (tell, mut saves) = mpsc::unbounded();
        self.store().when_session_saved(move |saved| {
            let _ = tell.unbounded_send(saved);
        });
        let first = saves.next().now_or_never().flatten();
        if first == Some(true) {
            return self.delete_saved_profile(deleted);
        }
        let me = self.weak();
        self.spawn(async move {
            let mut saves = futures::stream::iter(first).chain(saves);
            let mut told = false;
            while let Some(saved) = saves.next().await {
                let Some(me) = me.upgrade() else {
                    return;
                };
                if saved {
                    return me.delete_saved_profile(deleted);
                }
                if !std::mem::replace(&mut told, true) {
                    let name = &deleted.note.name;
                    me.notify(
                        ToastKind::Error,
                        format!(
                            "Ardia couldn't save that “{name}” was deleted. It keeps trying, and “{name}” comes back if you quit before that works"
                        ),
                    );
                }
            }
        });
    }

    fn delete_saved_profile(&self, deleted: DeletedProfile) {
        let DeletedProfile {
            note,
            engine,
            containers,
        } = deleted;
        let state = self.store().snapshot();
        let mut folder = self.folder_use(
            &state,
            chromium_profile_folder(&note.data),
            engine,
            !note.containers.is_empty(),
            state.profiles.keys(),
        );
        folder.said_to_stay = !note.whole_folder;
        let folder = folder.compare_on_disk();
        let deletes = folder.deletes;
        let whole = deletes == DeletedData::Everything;
        let mut removals = Vec::new();
        if whole {
            removals = self.remove_folder(folder);
            let stores = self.remove_webkit_stores(vec![note.data.clone()]);
            let left = stores.map(|gone| {
                if gone {
                    DataLeft::Nothing
                } else {
                    DataLeft::UntilRestart
                }
            });
            removals.push(left.boxed_local());
        } else {
            for (name, engine) in folder.engines {
                if !folder.shared {
                    self.close_blocker_for_profile(engine);
                    self.release_hidden_of_profile(engine);
                }
                self.leave_to_idle_sweep(name, engine);
            }
        }
        let asks_for_containers =
            deletes == DeletedData::OnlyContainers || state.profiles.contains_key(&note.profile);
        if !whole && asks_for_containers {
            let kept = |container: &ContainerData| {
                let mut profiles = state.profiles.values();
                profiles.any(|profile| profile.container(&container.container).is_some())
            };
            let own = containers.into_iter().filter(|container| !kept(container));
            removals.extend(own.map(|container| self.remove_container(container)));
        }
        let me = self.weak();
        let consent = crate::counted::token();
        self.spawn(async move {
            let left = join_all(removals).await;
            let worst = left.iter().copied().max().unwrap_or(DataLeft::Nothing);
            if whole {
                let count = if worst == DataLeft::Nothing {
                    "profile_data_removed"
                } else {
                    "profile_data_left"
                };
                ardia_telemetry::counts::add_for(consent.as_ref(), count, 1);
            }
            let Some(me) = me.upgrade() else {
                return;
            };
            if let Some((kind, message)) = worst.message(&note.name) {
                me.notify(kind, message);
            }
            let asks_again = left.iter().any(|left| match left {
                DataLeft::StillOnDisk | DataLeft::Unanswered => true,
                DataLeft::Refused => !whole,
                DataLeft::Nothing | DataLeft::UntilRestart => false,
            });
            if !asks_again && let Err(problem) = me.store().profile_data_deleted(&note) {
                log::warn!("a finished profile deletion is asked for again at launch: {problem}");
            }
        });
    }

    pub(crate) fn sweep_webkit_stores(&self) {
        let deleted = self
            .store()
            .read(|state| state.persisted.orphaned_profile_data.clone());
        if deleted.is_empty() || !webkit_stores::EXIST {
            return;
        }
        let me = self.weak();
        self.spawn(async move {
            let _ = webkit_stores::wait(STORES_CHECKED_AFTER).await;
            let Some(removal) = me.upgrade().map(|me| me.remove_webkit_stores(deleted)) else {
                return;
            };
            if !removal.await {
                log::info!("a deleted profile's WebKit data is tried again at the next launch");
            }
        });
    }

    fn webkit_stores_to_remove(&self, deleted: Vec<String>) -> Vec<String> {
        let state = self.store().snapshot();
        let gone = |key: &String| {
            let folder = chromium_profile_folder(key);
            let used = self.folder_use(&state, folder, None, false, state.profiles.keys());
            !state.persisted.deletions_wait
                && !ProfileId::new(key).is_incognito()
                && used.compare_on_disk().deletes == DeletedData::Everything
        };
        deleted.into_iter().filter(gone).collect()
    }

    fn remove_webkit_stores(&self, deleted: Vec<String>) -> LocalBoxFuture<'static, bool> {
        let me = self.weak();
        async move {
            let mut left = deleted;
            for pause in STORE_PAUSES {
                if !pause.is_zero() && webkit_stores::wait(pause).await.is_err() {
                    return false;
                }
                let Some(asked) = me.upgrade().map(|me| me.webkit_stores_to_remove(left)) else {
                    return false;
                };
                if asked.is_empty() {
                    return true;
                }
                left = match webkit_stores::remove(asked.clone()).await {
                    Ok(left) => left,
                    Err(_) => asked,
                };
                if left.is_empty() {
                    return true;
                }
            }
            false
        }
        .boxed_local()
    }

    fn remove_container(&self, mut container: ContainerData) -> Removal {
        container.engine_profile = container.engine_profile.filter(|id| {
            self.engine()
                .is_some_and(|engine| engine.profile_info(*id).is_ok())
        });
        let on_disk = self.engine().and_then(|engine| {
            let data = data_folder(engine.as_ref())?;
            let folder = ardia_engine::desktop::profile_folder_on_disk(
                &container.folder,
                engine.backend() == ardia_engine::EngineBackend::Windows,
            );
            Some(
                data.join(folder)
                    .join(container_folder(container.container.as_str())),
            )
        });
        let deleted = self.delete_container_data(container);
        async move {
            let answer = deleted.await.unwrap_or(Err(EngineError::Cancelled));
            let gone = on_disk.map(|folder| matches!(folder.try_exists(), Ok(false)));
            match (answer, gone) {
                (Err(EngineError::Unsupported(_)), None) | (_, Some(true)) => DataLeft::Nothing,
                (Ok(()), _) => DataLeft::StillOnDisk,
                (Err(problem), _) => DataLeft::after(&problem),
            }
        }
        .boxed_local()
    }

    fn remove_folder(&self, folder: ProfileFolder) -> Vec<Removal> {
        self.bridge
            .lock()
            .lifecycle
            .profiles
            .orphaned
            .retain(|_, current| folder.engines.iter().all(|(_, id)| id != current));
        let Some(engine) = self.engine() else {
            return vec![futures::future::ready(DataLeft::Unanswered).boxed_local()];
        };
        let engine = engine.as_ref();
        let data = data_folder(engine);
        let mut asked = Vec::new();
        for (name, id) in folder.engines {
            let path = match engine.profile_info(id) {
                Ok(info) if !info.destroyed => info.path,
                Err(problem) if !problem.is_gone() => String::new(),
                _ => {
                    self.close_blocker_for_profile(id);
                    continue;
                }
            };
            let recorded = Path::new(&path)
                .file_name()
                .and_then(|recorded| recorded.to_str())
                .filter(|recorded| same_folder_in(data.as_deref(), recorded, &name))
                .unwrap_or(&name);
            if !is_linked_folder(data.as_deref(), recorded) {
                asked.push((Some(id), recorded.to_owned()));
            } else if !self.close_orphaned_engine_profile(id, engine) {
                self.leave_to_idle_sweep(name, id);
            }
        }
        if asked.is_empty() {
            asked.push((None, folder.name));
        }
        let asked = asked.into_iter();
        asked
            .map(|(id, name)| self.remove_data(engine, id, &name))
            .collect()
    }

    fn remove_data(
        &self,
        engine: &dyn BrowserEngine,
        engine_profile: Option<EngineProfileId>,
        folder: &str,
    ) -> Removal {
        if let Some(profile) = engine_profile {
            self.close_blocker_for_profile(profile);
        }
        let args = serde_json::json!({ "folder": folder }).to_string();
        let reply = engine.call_service(DELETE_PROFILE_DATA, "", &args);
        if let Some(profile) = engine_profile {
            self.release_hidden_of_profile(profile);
        }
        async move {
            match reply.await {
                Ok(answer) if answer["deleted"] == true => DataLeft::Nothing,
                Ok(_) => DataLeft::UntilRestart,
                Err(problem) => DataLeft::after(&problem),
            }
        }
        .boxed_local()
    }
}

#[cfg_attr(test, path = "deletion/fake_webkit_stores.rs")]
mod webkit_stores;

#[cfg(test)]
mod tests;
