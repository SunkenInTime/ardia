use std::path::Path;
use std::sync::Arc;

use mobile_sync::companion::View;
use mobile_sync::{
    ChainStatus, CycleOutcome, EngineOptions, FsFolder, LocalBrowsing, LocalStore, LocalTabRecord,
    LocalVisitRecord, MemoryStore, SyncEngine as PhoneEngine, SyncFolder,
};
use state::actions::Action;
use state::history::{History, HistoryEntry};
use state::windows::WindowKind;
use state::{ProfileId, TabId};

use sync_protocol::spaces::SPACES_SCOPE;

use super::growth_invariants::{
    Node, bookmark_tree, copied_to_another_mac, enable_all_types, install_fake, node, pair,
};
use super::rebase_tests::{create_profile, del_profile};

const PHONE: &str = "iphoneaaaaaaaaaaaaaaaaaaaa";
const OTHER_PHONE: &str = "iphonebbbbbbbbbbbbbbbbbbbb";
const MAC_TAB: &str = "https://mac-tab.example/";
const MAC_SENT: &str = "https://mac-sent.example/";
const MAC_HISTORY: &str = "https://mac-history.example/";
const MAC_BOOKMARK: &str = "https://mac-bookmark.example/";
const MAC_LOGIN: (&str, &str, &str) = ("https://mac-login.example", "ann", "mac secret");
const PHONE_TAB: &str = "https://phone-tab.example/";
const PHONE_SENT: &str = "https://phone-sent.example/";
const PHONE_HISTORY: &str = "https://phone-history.example/";
const PHONE_BOOKMARK: &str = "https://phone-bookmark.example/";
const PHONE_LOGIN: (&str, &str, &str) = ("https://phone-login.example", "bea", "phone secret");

fn open_tab(mac: &Node, url: &str) -> TabId {
    let window = mac
        .store
        .dispatch(Action::OpenWindow {
            kind: WindowKind::Main,
            profile: Some(ProfileId::default_profile()),
            url: Some(url.to_owned()),
            frame: None,
        })
        .unwrap()
        .window
        .unwrap();
    mac.store.snapshot().windows[&window].tab_ids[0].clone()
}

fn seed_mac(mac: &Node) {
    let now = state::store::now_ms();
    let mut next = (*mac.store.snapshot()).clone();
    let engine = next.engine_profile(&ProfileId::default_profile());
    let entry = HistoryEntry {
        url: MAC_HISTORY.into(),
        title: "Mac history".into(),
        favicon: None,
        visits: 2,
        last_visit: now - 1_000,
        visit_times: vec![now - 5_000, now - 1_000],
        earlier_visit: None,
    };
    Arc::make_mut(&mut next.history)
        .insert(engine.clone(), Arc::new(History::from_entries(vec![entry])));
    let tree = bookmark_tree(vec![(
        "0000000a-1111-4111-8111-00000000000a",
        "bar@default",
        Some(MAC_BOOKMARK),
        "Mac bookmark",
    )]);
    Arc::make_mut(&mut next.bookmarks).insert(engine, Arc::new(tree));
    mac.store.replace(next);
    let (origin, user, password) = MAC_LOGIN;
    mac.data
        .lock()
        .logins
        .push((origin.into(), user.into(), password.into()));
}

fn mac_cycles(mac: &Node, n: usize) {
    for _ in 0..n {
        install_fake(&mac.engine, mac.fake.clone());
        mac.engine.run_cycle_now(false, true);
    }
}

fn phone_browsing() -> LocalBrowsing {
    let now = state::store::now_ms();
    LocalBrowsing {
        device_name: "Bea's iPhone".into(),
        tabs: Some(vec![LocalTabRecord {
            url: PHONE_TAB.into(),
            title: "Phone tab".into(),
            last_active_ms: now - 2_000,
            profile_sync_id: None,
        }]),
        visits: Some(vec![LocalVisitRecord {
            url: PHONE_HISTORY.into(),
            title: "Phone history".into(),
            visited_at_ms: vec![now - 9_000, now - 3_000],
            profile_sync_id: None,
        }]),
        fetched_due: Vec::new(),
    }
}

struct Phone {
    engine: PhoneEngine,
    entropy: Vec<u8>,
}

impl Phone {
    fn pair(mac: &Node, folder: &Path, device: &str) -> Phone {
        let words = mac.engine.recovery_words().unwrap().join(" ");
        let entropy = mobile_sync::keys::entropy_of(&words).unwrap();
        let store: Arc<dyn LocalStore> = Arc::new(MemoryStore::new());
        PhoneEngine::prepare_fresh(store.as_ref(), device, &[]).unwrap();
        let folder: Arc<dyn SyncFolder> = Arc::new(FsFolder::new(folder));
        let engine = PhoneEngine::new(
            device,
            entropy.as_slice(),
            folder,
            "file:///sync/",
            store,
            EngineOptions::default(),
        )
        .unwrap();
        Phone {
            engine,
            entropy: entropy.to_vec(),
        }
    }

    fn cycle(&mut self) -> CycleOutcome {
        let outcome = self.engine.cycle(&phone_browsing(), false, None).unwrap();
        assert_eq!(outcome.status, ChainStatus::Ok);
        outcome
    }

    fn view(&mut self) -> View {
        self.engine.forget_view();
        self.cycle().snapshot.unwrap().view
    }
}

fn paired_mac() -> (tempfile::TempDir, Node) {
    let folder = tempfile::tempdir().unwrap();
    let mac = node("Ann's MacBook Pro");
    enable_all_types(&mac.engine);
    seed_mac(&mac);
    open_tab(&mac, MAC_TAB);
    mac.engine
        .turn_on(&folder.path().to_string_lossy())
        .unwrap();
    mac_cycles(&mac, 2);
    (folder, mac)
}

fn sync_id_of(mac: &Node) -> String {
    mac.engine.doc.lock().profiles["default"].sync_id.clone()
}

#[test]
fn the_phone_reads_what_the_macs_rust_sync_wrote() {
    let (folder, mac) = paired_mac();
    let mut phone = Phone::pair(&mac, folder.path(), PHONE);
    phone.cycle();
    mac_cycles(&mac, 1);
    let sent = open_tab(&mac, MAC_SENT);
    assert!(
        mac.engine.send_tab(&sent, PHONE),
        "the Mac offers the phone as a send target"
    );
    mac_cycles(&mac, 1);
    let outcome = phone.cycle();
    assert!(
        outcome
            .received
            .iter()
            .any(|r| r.url == MAC_SENT
                && r.from_device_id == mac.engine.published().device_id.unwrap()),
        "send: {:?}",
        outcome.received
    );
    let view = phone.view();
    let me = mac.engine.published().device_id.unwrap();
    let device = view
        .devices
        .iter()
        .find(|d| d.id == me)
        .expect("dev: from the Mac");
    assert_eq!(device.name, "Ann's MacBook Pro");
    assert!(device.can_receive_tabs);
    let profile = view
        .profiles
        .iter()
        .find(|p| p.sync_id == sync_id_of(&mac))
        .expect("prof: from the Mac");
    assert!(
        profile
            .device_tabs
            .iter()
            .any(|d| d.device_id == me && d.tabs.iter().any(|t| t.url == MAC_TAB)),
        "tabs: {:?}",
        profile.device_tabs
    );
    assert!(
        profile
            .history
            .iter()
            .any(|h| h.url == MAC_HISTORY && h.visits >= 2.0),
        "h: {:?}",
        profile.history
    );
    let mut stack = profile.bookmarks.clone();
    let mut found = false;
    while let Some(b) = stack.pop() {
        found |= b.url.as_deref() == Some(MAC_BOOKMARK);
        stack.extend(b.children.unwrap_or_default());
    }
    assert!(found, "bm: {:?}", profile.bookmarks);
    let (origin, user, password) = MAC_LOGIN;
    let login = view
        .logins
        .iter()
        .find(|o| o.owner == profile.logins_owner)
        .and_then(|o| {
            o.logins
                .iter()
                .find(|l| l.origin == origin && l.username == user)
        })
        .expect("pws: from the Mac");
    assert_eq!(
        phone
            .engine
            .open_password(&login.sealed, origin, user, &phone.entropy)
            .unwrap()
            .as_str(),
        password
    );
}

#[test]
fn the_macs_rust_sync_applies_what_the_phone_wrote() {
    let (folder, mac) = paired_mac();
    let mut phone = Phone::pair(&mac, folder.path(), OTHER_PHONE);
    phone.cycle();
    mac_cycles(&mac, 1);
    let view = phone.view();
    let me = mac.engine.published().device_id.unwrap();
    let profile = view
        .profiles
        .iter()
        .find(|p| p.sync_id == sync_id_of(&mac))
        .unwrap()
        .clone();
    phone
        .engine
        .send(
            PHONE_SENT,
            "Phone sent",
            &me,
            &profile.sync_id,
            "phonesendaaaaaaaaaaaaaaaaa",
            None,
        )
        .unwrap();
    assert!(
        phone
            .engine
            .add_bookmark(PHONE_BOOKMARK, "Phone bookmark", &profile.sync_id)
            .unwrap()
    );
    let (origin, user, password) = PHONE_LOGIN;
    let sealed = phone
        .engine
        .seal_password(password, origin, user, &phone.entropy)
        .unwrap();
    phone
        .engine
        .save_login(
            &profile.logins_owner,
            origin,
            user,
            &sealed,
            &profile.sync_id,
        )
        .unwrap();
    phone.cycle();
    phone.cycle();
    mac_cycles(&mac, 3);

    let published = mac.engine.published();
    assert!(
        published.view.devices.iter().any(|d| d.id == OTHER_PHONE),
        "dev: {:?}",
        published.view.devices
    );
    let remote = &published.view.remote_tabs[&ProfileId::default_profile()];
    assert!(
        remote
            .iter()
            .any(|d| d.device_id == OTHER_PHONE && d.tabs.iter().any(|t| t.url == PHONE_TAB)),
        "tabs: {remote:?}"
    );
    let state = mac.store.snapshot();
    assert!(
        state.tabs.values().any(|t| t.url == PHONE_SENT),
        "send: the Mac opened the sent tab"
    );
    let calls = mac.fake.calls.lock().clone();
    assert!(
        calls.iter().any(
            |(name, args)| name == "ac_history_add" && args.to_string().contains(PHONE_HISTORY)
        ),
        "h: {:?}",
        calls.iter().map(|(n, _)| n).collect::<Vec<_>>()
    );
    let engine = state.engine_profile(&ProfileId::default_profile());
    assert!(
        state.bookmarks[&engine].find_url(PHONE_BOOKMARK).is_some(),
        "bm: the Mac applied the phone's bookmark"
    );
    let logins = mac.data.lock().logins.clone();
    assert!(
        logins
            .iter()
            .any(|(o, u, p)| o == origin && u == user && p == password),
        "pws: {:?}",
        logins.iter().map(|(o, u, _)| (o, u)).collect::<Vec<_>>()
    );
}

fn named(mac: &Node, name: &str) -> ProfileId {
    let state = mac.store.snapshot();
    let found = state.profiles.iter().find(|(_, p)| p.name == name);
    found.expect("the profile is on this Mac").0.clone()
}

fn space_of(mac: &Node, profile: &ProfileId) -> String {
    mac.engine.doc.lock().profiles[profile.as_str()]
        .sync_id
        .clone()
}

fn files_under(folder: &Path) -> Vec<std::path::PathBuf> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap().map(Result::unwrap) {
        if entry.file_type().unwrap().is_dir() {
            files.extend(files_under(&entry.path()));
        } else {
            files.push(entry.path());
        }
    }
    files.sort();
    files
}

fn settle(macs: &[&Node]) {
    for _ in 0..3 {
        for mac in macs {
            mac_cycles(mac, 1);
        }
    }
}

struct Household {
    folder: tempfile::TempDir,
    desk: Node,
    laptop: Node,
    phone: Phone,
    work: String,
    words: String,
}

fn household() -> Household {
    let folder = tempfile::tempdir().unwrap();
    let (desk, laptop) = (node("Desk"), node("Laptop"));
    let on_desk = create_profile(&desk.store, "Work");
    create_profile(&laptop.store, "Work");
    pair(&desk, &laptop, folder.path());
    settle(&[&desk, &laptop]);
    let work = space_of(&desk, &on_desk);
    assert_eq!(space_of(&laptop, &named(&laptop, "Work")), work);
    let desk_words = desk.engine.recovery_words().unwrap().join(" ");
    let id = mobile_sync::keys::new_device_id().unwrap();
    let phone = Phone::pair(&desk, folder.path(), &id);
    let mut household = Household {
        folder,
        desk,
        laptop,
        phone,
        work,
        words: desk_words,
    };
    assert!(household.phone_lists_work());
    household
}

impl Household {
    fn delete_on(&self, mac: &Node) {
        let work = named(mac, "Work");
        del_profile(&mac.store, &work);
        settle(&[mac]);
        mac.store.tell_sync_deleted(&work).unwrap();
        settle(&[mac]);
    }

    fn rejoin(&self, mac: &Node) {
        let words = self.desk.engine.recovery_words().unwrap().join(" ");
        let path = self.folder.path().to_string_lossy().into_owned();
        mac.engine.enter_phrase(&path, &words).unwrap();
        settle(&[mac]);
    }

    fn unreadable_spaces_file(&self) -> std::path::PathBuf {
        let spaces = state::sync_engine::sync_core::SyncKeys::new(&self.phone.entropy)
            .scope_tag(SPACES_SCOPE);
        let mut files = files_under(self.folder.path()).into_iter();
        let whole = files.find(|file| file.parent().unwrap().ends_with(&spaces));
        let broken = whole.unwrap().with_file_name(format!(
            "{}.{}",
            state::sync_engine::sync_core::new_file_id().unwrap(),
            state::sync_engine::sync_core::vault::FILE_EXTENSION
        ));
        std::fs::write(&broken, b"half a file").unwrap();
        broken
    }

    fn told_to_clear(&mut self) -> Vec<String> {
        let cleared = self.phone.cycle().deleted_spaces;
        cleared.into_iter().map(|space| space.space_id).collect()
    }

    fn phone_lists_work(&mut self) -> bool {
        let view = self.phone.view();
        view.profiles.iter().any(|p| p.sync_id == self.work)
    }

    fn keeps_everything(&mut self) {
        assert_eq!(self.told_to_clear(), Vec::<String>::new());
        assert!(self.phone_lists_work());
    }

    fn clears_work(&mut self) {
        assert_eq!(self.told_to_clear(), std::slice::from_ref(&self.work));
        assert!(!self.phone_lists_work());
    }
}

#[test]
fn phones_clear_a_space_only_after_the_last_mac_deleted_it() {
    let mut home = household();
    home.delete_on(&home.desk);
    home.keeps_everything();
    settle(&[&home.laptop, &home.desk]);
    home.keeps_everything();
    home.laptop = copied_to_another_mac(&home.laptop, "Laptop");
    settle(&[&home.laptop]);
    home.delete_on(&home.laptop);
    home.clears_work();
    settle(&[&home.desk, &home.laptop]);
    home.clears_work();

    let added = home.desk.engine.add_remote_profile(&home.work);
    assert!(added.is_some());
    settle(&[&home.desk]);
    home.keeps_everything();
}

#[test]
fn a_mac_that_stopped_syncing_with_the_space_still_counts_until_it_deletes_it() {
    for renamed in [false, true] {
        let mut home = household();
        home.laptop.engine.stop(false);
        let on_laptop = named(&home.laptop, "Work");
        assert!(home.laptop.engine.published().profiles.is_empty());
        assert!(home.laptop.engine.was_synced(&on_laptop));
        assert!(!home.laptop.engine.was_synced(&ProfileId::new("never")));
        settle(&[&home.desk]);
        home.delete_on(&home.desk);
        home.keeps_everything();
        let rename = |name: &str| {
            home.laptop
                .store
                .dispatch(Action::UpdateProfile {
                    profile: on_laptop.clone(),
                    patch: state::actions::ProfilePatch {
                        name: Some(name.to_owned()),
                        ..Default::default()
                    },
                })
                .unwrap();
        };
        if renamed {
            rename("Job");
        }
        home.rejoin(&home.laptop);
        assert_eq!(space_of(&home.laptop, &on_laptop) == home.work, !renamed);
        if renamed {
            rename("Work");
        }
        home.keeps_everything();
        home.delete_on(&home.laptop);
        assert!(home.told_to_clear().contains(&home.work));
    }
}

#[test]
fn a_mac_removed_from_sync_still_counts() {
    let mut home = household();
    let laptop = home.laptop.engine.published().device_id.unwrap();
    assert!(home.desk.engine.remove_device(&laptop));
    settle(&[&home.desk]);
    home.delete_on(&home.desk);
    home.keeps_everything();
}

#[test]
fn a_mac_set_up_from_a_copy_of_another_counts_on_its_own() {
    for syncing in [true, false] {
        let mut home = household();
        home.delete_on(&home.laptop);
        if !syncing {
            home.laptop.engine.stop(false);
            home.desk.engine.stop(false);
        }
        let moved = copied_to_another_mac(&home.desk, "New Mac");
        if syncing {
            assert_eq!(
                moved.engine.published().status.state,
                state::sync_api::SyncState::Locked
            );
        }
        let words = home.words.clone();
        let path = home.folder.path().to_string_lossy().into_owned();
        let macs: &[&Node] = if syncing {
            &[&moved]
        } else {
            &[&home.desk, &moved]
        };
        for mac in macs {
            mac.engine.enter_phrase(&path, &words).unwrap();
            settle(&[mac]);
        }
        assert_ne!(
            moved.engine.published().device_id,
            home.desk.engine.published().device_id
        );
        settle(&[&home.desk, &moved]);
        home.keeps_everything();
        home.delete_on(&home.desk);
        home.keeps_everything();
        home.delete_on(&moved);
        home.clears_work();
    }
}

#[test]
fn two_macs_sharing_one_device_id_from_an_older_version_each_count() {
    for (on_desk, on_copy, rejoins) in
        [(12, 0, false), (0, 12, false), (0, 0, false), (12, 1, true)]
    {
        let mut home = household();
        home.delete_on(&home.laptop);
        let ledger = home.desk.engine.doc.lock().extra.shift_remove("spaces");
        let said = home
            .desk
            .engine
            .inner
            .lock()
            .scopes
            .shift_remove(SPACES_SCOPE);
        let copy = copied_to_another_mac(&home.desk, "Copy");
        let mut inner = home.desk.engine.inner.lock();
        inner.scopes.insert(SPACES_SCOPE.to_owned(), said.unwrap());
        inner
            .doc
            .lock()
            .extra
            .insert("spaces".to_owned(), ledger.unwrap());
        drop(inner);
        assert_eq!(
            copy.engine.published().device_id,
            home.desk.engine.published().device_id
        );
        for (on_the_desk, edits) in [(true, on_desk), (false, on_copy)] {
            let mac = if on_the_desk { &home.desk } else { &copy };
            for edit in 0..edits {
                create_profile(&mac.store, &format!("Extra {edit}"));
                mac_cycles(mac, 1);
            }
            home.keeps_everything();
        }
        settle(&[&copy]);
        if rejoins {
            home.desk.engine.stop(false);
            let path = home.folder.path().to_string_lossy().into_owned();
            home.desk.engine.enter_phrase(&path, &home.words).unwrap();
            settle(&[&home.desk]);
        }
        home.keeps_everything();
        home.delete_on(&home.desk);
        home.keeps_everything();
        settle(&[&copy, &home.desk]);
        home.keeps_everything();
        let files = || files_under(home.folder.path());
        let before = files();
        settle(&[&copy, &home.desk]);
        assert_eq!(files(), before);
        home.delete_on(&copy);
        home.clears_work();
    }
}

#[test]
fn a_space_added_while_another_file_is_unreadable_is_announced_at_once() {
    let mut home = household();
    home.delete_on(&home.laptop);
    let broken = home.unreadable_spaces_file();
    home.laptop.engine.add_remote_profile(&home.work).unwrap();
    settle(&[&home.laptop]);
    let settled = state::sync_engine::scope::pull_settled(
        &home.laptop.engine.inner.lock().scopes[SPACES_SCOPE],
    );
    assert!(!settled);
    std::fs::remove_file(&broken).unwrap();
    home.delete_on(&home.desk);
    home.keeps_everything();
}

#[test]
fn an_older_sync_file_put_back_never_releases_a_space_the_mac_has() {
    let mut home = household();
    let restored = copied_to_another_mac(&home.desk, "Desk");
    let side = create_profile(&home.desk.store, "Side");
    settle(&[&home.desk]);
    let space = space_of(&home.desk, &side);
    settle(&[&home.laptop]);
    let on_laptop = home.laptop.engine.add_remote_profile(&space).unwrap();
    settle(&[&home.laptop, &home.desk]);
    let now = (*home.desk.store.snapshot()).clone();
    restored.store.replace(now);
    settle(&[&restored]);
    assert_ne!(space_of(&restored, &side), space);
    for later in 0..6 {
        create_profile(&restored.store, &format!("Later {later}"));
        settle(&[&restored]);
    }
    del_profile(&home.laptop.store, &on_laptop);
    home.laptop.store.tell_sync_deleted(&on_laptop).unwrap();
    settle(&[&home.laptop, &restored]);
    assert_eq!(home.told_to_clear(), Vec::<String>::new());
}

#[test]
fn a_space_added_after_an_older_sync_file_was_put_back_is_still_announced() {
    let mut home = household();
    let restored = copied_to_another_mac(&home.desk, "Desk");
    let on_laptop = create_profile(&home.laptop.store, "Side");
    settle(&[&home.laptop]);
    let side = space_of(&home.laptop, &on_laptop);
    for later in 0..6 {
        create_profile(&home.desk.store, &format!("Later {later}"));
        settle(&[&home.desk]);
    }
    home.keeps_everything();
    settle(&[&restored]);
    assert!(restored.engine.add_remote_profile(&side).is_some());
    settle(&[&restored]);
    home.keeps_everything();
    del_profile(&home.laptop.store, &on_laptop);
    home.laptop.store.tell_sync_deleted(&on_laptop).unwrap();
    settle(&[&home.laptop]);
    assert_eq!(home.told_to_clear(), Vec::<String>::new());
}

#[test]
fn a_mac_restored_from_a_backup_made_before_it_deleted_the_space_still_has_it() {
    for newcomer in [false, true] {
        let mut home = household();
        let backup = copied_to_another_mac(&home.desk, "Desk");
        home.delete_on(&home.desk);
        home.keeps_everything();
        let third = node("Third");
        if newcomer {
            enable_all_types(&third.engine);
            home.rejoin(&third);
        }
        settle(&[&backup]);
        home.delete_on(&home.laptop);
        home.keeps_everything();
        settle(&[&backup, &home.laptop]);
        home.keeps_everything();
    }
}

#[test]
fn a_restored_mac_that_turns_sync_off_and_on_keeps_every_space_it_told_of() {
    let mut home = household();
    let restored = copied_to_another_mac(&home.desk, "Desk");
    let side = create_profile(&home.desk.store, "Side");
    settle(&[&home.desk, &home.laptop]);
    let space = space_of(&home.desk, &side);
    let on_laptop = home.laptop.engine.add_remote_profile(&space).unwrap();
    settle(&[&home.laptop, &home.desk]);
    restored
        .store
        .replace((*home.desk.store.snapshot()).clone());
    restored.engine.stop(false);
    home.rejoin(&restored);
    del_profile(&home.laptop.store, &on_laptop);
    home.laptop.store.tell_sync_deleted(&on_laptop).unwrap();
    settle(&[&home.laptop, &restored]);
    assert_eq!(home.told_to_clear(), Vec::<String>::new());
}

fn new_files(folder: &Path, before: &[std::path::PathBuf]) -> Vec<std::path::PathBuf> {
    let mut files = files_under(folder);
    files.retain(|file| !before.contains(file));
    files
}

#[test]
fn a_deletion_whose_file_never_reached_the_folder_is_told_after_a_relaunch() {
    let mut home = household();
    home.delete_on(&home.laptop);
    let before = files_under(home.folder.path());
    home.delete_on(&home.desk);
    for file in new_files(home.folder.path(), &before) {
        std::fs::remove_file(file).unwrap();
    }
    home.keeps_everything();
    home.desk = copied_to_another_mac(&home.desk, "Desk");
    settle(&[&home.desk]);
    home.clears_work();
}

#[test]
fn a_mac_that_cannot_read_its_own_last_file_at_launch_stays_the_same_computer() {
    for restored in [false, true] {
        let mut home = household();
        let earlier = copied_to_another_mac(&home.desk, "Desk");
        let before = files_under(home.folder.path());
        let side = create_profile(&home.desk.store, "Side");
        settle(&[&home.desk]);
        let space = space_of(&home.desk, &side);
        let unread: Vec<_> = new_files(home.folder.path(), &before)
            .into_iter()
            .map(|file| (std::fs::read(&file).unwrap(), file))
            .collect();
        settle(&[&home.laptop]);
        let on_laptop = home.laptop.engine.add_remote_profile(&space).unwrap();
        settle(&[&home.laptop]);
        home.desk = copied_to_another_mac(&home.desk, "Desk");
        settle(&[&home.desk]);
        let now = (*home.desk.store.snapshot()).clone();
        home.desk = if restored {
            earlier.store.replace(now);
            earlier
        } else {
            copied_to_another_mac(&home.desk, "Desk")
        };
        for (_, file) in &unread {
            std::fs::write(file, b"half a file").unwrap();
        }
        settle(&[&home.desk]);
        for (whole, file) in &unread {
            std::fs::write(file, whole).unwrap();
        }
        settle(&[&home.desk]);
        del_profile(&home.laptop.store, &on_laptop);
        home.laptop.store.tell_sync_deleted(&on_laptop).unwrap();
        settle(&[&home.laptop, &home.desk]);
        assert_eq!(home.told_to_clear(), Vec::<String>::new());
        if !restored {
            home.delete_on(&home.laptop);
            home.delete_on(&home.desk);
            home.clears_work();
        }
    }
}

fn hide(files: Vec<std::path::PathBuf>) -> Vec<(Vec<u8>, std::path::PathBuf)> {
    let read = |file: std::path::PathBuf| (std::fs::read(&file).unwrap(), file);
    let hidden: Vec<_> = files.into_iter().map(read).collect();
    for (_, file) in &hidden {
        std::fs::write(file, b"half a file").unwrap();
    }
    hidden
}

#[test]
fn a_space_added_back_while_the_deletion_is_unread_or_absent_keeps_it_on_phones() {
    for absent in [false, true] {
        let mut home = household();
        settle(&[&home.laptop, &home.desk]);
        let before = files_under(home.folder.path());
        home.delete_on(&home.desk);
        home.keeps_everything();
        home.desk = copied_to_another_mac(&home.desk, "Desk");
        let unread = hide(new_files(home.folder.path(), &before));
        for (_, file) in unread.iter().filter(|_| absent) {
            std::fs::remove_file(file).unwrap();
        }
        assert!(home.desk.engine.add_remote_profile(&home.work).is_some());
        settle(&[&home.desk]);
        for (whole, file) in unread {
            std::fs::write(file, whole).unwrap();
        }
        home.delete_on(&home.laptop);
        home.keeps_everything();
        settle(&[&home.desk]);
        home.delete_on(&home.desk);
        home.clears_work();
    }
}

#[test]
fn a_restored_mac_that_joined_with_unread_files_does_not_block_other_spaces() {
    let mut home = household();
    let restored = copied_to_another_mac(&home.desk, "Desk");
    let before = files_under(home.folder.path());
    create_profile(&home.desk.store, "Side");
    settle(&[&home.desk]);
    let unread = hide(new_files(home.folder.path(), &before));
    restored.engine.stop(false);
    home.rejoin(&restored);
    for (whole, file) in unread {
        std::fs::write(file, whole).unwrap();
    }
    settle(&[&restored]);
    let later = create_profile(&home.laptop.store, "Later");
    settle(&[&home.laptop, &restored]);
    let space = space_of(&home.laptop, &later);
    assert_eq!(home.told_to_clear(), Vec::<String>::new());
    del_profile(&home.laptop.store, &later);
    home.laptop.store.tell_sync_deleted(&later).unwrap();
    settle(&[&home.laptop]);
    assert_eq!(home.told_to_clear(), [space]);
}

#[test]
fn a_space_made_after_a_new_id_was_taken_is_not_held_under_the_old_one() {
    let mut home = household();
    let restored = copied_to_another_mac(&home.desk, "Desk");
    let before = files_under(home.folder.path());
    create_profile(&home.desk.store, "Side");
    settle(&[&home.desk]);
    let unread = hide(new_files(home.folder.path(), &before));
    restored.engine.stop(false);
    home.rejoin(&restored);
    let broken = home.unreadable_spaces_file();
    for (whole, file) in unread {
        std::fs::write(file, whole).unwrap();
    }
    settle(&[&restored]);
    let later = create_profile(&restored.store, "Later");
    settle(&[&restored]);
    std::fs::remove_file(broken).unwrap();
    settle(&[&restored]);
    let space = space_of(&restored, &later);
    assert_eq!(home.told_to_clear(), Vec::<String>::new());
    del_profile(&restored.store, &later);
    restored.store.tell_sync_deleted(&later).unwrap();
    settle(&[&restored]);
    assert_eq!(home.told_to_clear(), [space]);
}

#[test]
fn a_new_setup_says_nothing_of_a_space_from_an_older_one() {
    for deleted_before in [true, false] {
        let mut home = household();
        if deleted_before {
            home.delete_on(&home.desk);
            home.keeps_everything();
        }
        home.desk.engine.stop(false);
        let second = tempfile::tempdir().unwrap();
        let path = second.path().to_string_lossy().into_owned();
        home.desk.engine.turn_on(&path).unwrap();
        settle(&[&home.desk]);
        if !deleted_before {
            home.delete_on(&home.desk);
        }
        let id = mobile_sync::keys::new_device_id().unwrap();
        let mut phone = Phone::pair(&home.desk, second.path(), &id);
        let told = phone.cycle().deleted_spaces;
        assert!(told.iter().all(|space| space.space_id != home.work));

        home.desk.engine.stop(false);
        let path = home.folder.path().to_string_lossy().into_owned();
        home.desk.engine.enter_phrase(&path, &home.words).unwrap();
        settle(&[&home.desk, &home.laptop]);
        home.keeps_everything();
        home.delete_on(&home.laptop);
        home.clears_work();
    }
}

#[test]
fn an_old_hold_still_waiting_when_sync_is_turned_off_and_on_blocks_no_space() {
    let mut home = household();
    let restored = copied_to_another_mac(&home.desk, "Desk");
    let before = files_under(home.folder.path());
    create_profile(&home.desk.store, "Side");
    settle(&[&home.desk]);
    let unread = hide(new_files(home.folder.path(), &before));
    create_profile(&restored.store, "Own");
    settle(&[&restored]);
    let broken = home.unreadable_spaces_file();
    for (whole, file) in unread {
        std::fs::write(file, whole).unwrap();
    }
    settle(&[&restored]);
    restored.engine.stop(false);
    std::fs::remove_file(broken).unwrap();
    home.rejoin(&restored);
    let later = create_profile(&home.laptop.store, "Later");
    settle(&[&home.laptop, &restored]);
    let space = space_of(&home.laptop, &later);
    assert_eq!(home.told_to_clear(), Vec::<String>::new());
    del_profile(&home.laptop.store, &later);
    home.laptop.store.tell_sync_deleted(&later).unwrap();
    settle(&[&home.laptop]);
    assert_eq!(home.told_to_clear(), [space]);
}

#[test]
fn a_copy_that_took_a_new_id_never_answers_for_the_copy_still_joining() {
    let mut home = household();
    let copy = copied_to_another_mac(&home.desk, "Desk");
    create_profile(&home.desk.store, "Side");
    settle(&[&home.desk, &copy]);
    home.delete_on(&home.laptop);
    home.delete_on(&home.desk);
    home.keeps_everything();
    home.desk.engine.stop(false);
    create_profile(&home.desk.store, "Work");
    let unread = hide(files_under(home.folder.path()).split_off(1));
    let words = home.words.clone();
    let path = home.folder.path().to_string_lossy().into_owned();
    home.desk.engine.enter_phrase(&path, &words).unwrap();
    settle(&[&home.desk]);
    for (whole, file) in unread {
        std::fs::write(file, whole).unwrap();
    }
    let work = named(&copy, "Work");
    del_profile(&copy.store, &work);
    copy.store.tell_sync_deleted(&work).unwrap();
    settle(&[&copy]);
    home.keeps_everything();
    settle(&[&home.desk]);
    assert_eq!(space_of(&home.desk, &named(&home.desk, "Work")), home.work);
    home.keeps_everything();
}

#[test]
fn a_mac_put_away_with_unread_files_holds_only_the_spaces_it_has() {
    let mut home = household();
    home.delete_on(&home.laptop);
    let before = files_under(home.folder.path());
    create_profile(&home.laptop.store, "Side");
    settle(&[&home.laptop]);
    home.laptop = copied_to_another_mac(&home.laptop, "Laptop");
    let unread = hide(new_files(home.folder.path(), &before));
    create_profile(&home.laptop.store, "Later");
    settle(&[&home.laptop]);
    for (whole, file) in unread {
        std::fs::write(file, whole).unwrap();
    }
    home.delete_on(&home.desk);
    home.clears_work();
}

#[test]
fn a_mac_whose_last_file_is_missing_from_the_folder_for_a_while_stays_the_same_computer() {
    let mut home = household();
    home.delete_on(&home.laptop);
    let before = files_under(home.folder.path());
    create_profile(&home.desk.store, "Side");
    settle(&[&home.desk]);
    home.desk = copied_to_another_mac(&home.desk, "Desk");
    settle(&[&home.desk]);
    home.desk = copied_to_another_mac(&home.desk, "Desk");
    let missing = hide(new_files(home.folder.path(), &before));
    for (_, file) in &missing {
        std::fs::remove_file(file).unwrap();
    }
    settle(&[&home.desk]);
    for (whole, file) in missing {
        std::fs::write(file, whole).unwrap();
    }
    settle(&[&home.desk]);
    home.delete_on(&home.desk);
    home.clears_work();
}

#[test]
fn two_live_copies_on_one_machine_each_count_and_stop_writing() {
    let mut home = household();
    home.delete_on(&home.laptop);
    let copy = copied_to_another_mac(&home.desk, "Desk");
    settle(&[&copy, &home.desk]);
    home.delete_on(&copy);
    settle(&[&home.desk, &copy]);
    home.keeps_everything();
    let before = files_under(home.folder.path());
    settle(&[&home.desk, &copy, &home.desk]);
    assert_eq!(files_under(home.folder.path()), before);
    home.keeps_everything();
}

#[test]
fn a_mac_that_joins_after_the_deletion_does_not_bring_the_space_back() {
    let mut home = household();
    home.delete_on(&home.desk);
    home.delete_on(&home.laptop);
    let cleared = home.phone.cycle().deleted_spaces.into_iter();
    let receipts = cleared.map(|space| (space.space_id, space.receipt));
    home.phone.engine.set_space_receipts(receipts.collect());
    let third = node("Third");
    enable_all_types(&third.engine);
    let words = home.desk.engine.recovery_words().unwrap().join(" ");
    let path = home.folder.path().to_string_lossy().into_owned();
    third.engine.enter_phrase(&path, &words).unwrap();
    for _ in 0..4 {
        mac_cycles(&third, 1);
        assert_eq!(home.told_to_clear(), Vec::<String>::new());
        assert!(!home.phone_lists_work());
    }
}

#[test]
fn a_mac_still_joining_with_its_own_copy_keeps_the_space_on_phones() {
    let mut home = household();
    home.delete_on(&home.desk);
    home.delete_on(&home.laptop);
    let third = node("Third");
    create_profile(&third.store, "Work");
    enable_all_types(&third.engine);
    let words = home.desk.engine.recovery_words().unwrap().join(" ");
    let path = home.folder.path().to_string_lossy().into_owned();
    third.engine.enter_phrase(&path, &words).unwrap();
    for _ in 0..4 {
        mac_cycles(&third, 1);
        home.keeps_everything();
    }
    assert_eq!(space_of(&third, &named(&third, "Work")), home.work);
}

#[test]
fn leaving_sync_or_taking_a_space_out_of_it_never_clears_a_phone() {
    let mut home = household();
    let on_laptop = named(&home.laptop, "Work");
    home.laptop.engine.set_profile_synced(&on_laptop, false);
    settle(&[&home.laptop]);
    home.keeps_everything();
    home.delete_on(&home.desk);
    home.keeps_everything();
    settle(&[&home.desk]);
    assert!(home.desk.engine.remove_remote_profile(&home.work));
    settle(&[&home.desk]);
    assert_eq!(home.told_to_clear(), Vec::<String>::new());

    let mut home = household();
    home.laptop.engine.stop(false);
    home.desk.engine.stop(false);
    home.keeps_everything();
}

#[test]
fn a_profile_whose_data_stays_on_the_mac_never_clears_a_phone() {
    let mut home = household();
    let on_laptop = named(&home.laptop, "Work");
    let sharing = create_profile(&home.laptop.store, "Side");
    home.laptop
        .store
        .dispatch(Action::ShareProfileData {
            profile: sharing,
            with: on_laptop,
        })
        .unwrap();
    settle(&[&home.laptop]);
    del_profile(&home.laptop.store, &named(&home.laptop, "Work"));
    settle(&[&home.laptop]);
    home.delete_on(&home.desk);
    home.keeps_everything();

    let personal = ProfileId::default_profile();
    let default_space = space_of(&home.desk, &personal);
    for mac in [&home.desk, &home.laptop] {
        create_profile(&mac.store, "Other");
        settle(&[mac]);
        del_profile(&mac.store, &personal);
        settle(&[mac]);
    }
    assert_eq!(home.told_to_clear(), Vec::<String>::new());
    let view = home.phone.view();
    assert!(view.profiles.iter().any(|p| p.sync_id == default_space));
}
