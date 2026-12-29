use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::super::codec::{CURRENT, decode_current, parse_gen_dir};
use super::super::invariants::Broken;
use super::super::writer::STORE_DIR;
use super::recording::{Op, Variant};
use super::world::{Driver, Launched, MakeDriver, Noted, View, World};

#[derive(Clone, Debug)]
pub enum Step {
    Launch,
    TurnOn(&'static str),
    Join(&'static str),
    AddProfile(&'static str, &'static str),
    UserSets(&'static str, &'static str, Option<&'static str>),
    UserDeletesProfile(&'static str),
    SessionRestoredWithout(&'static str),
    OtherWrites(&'static str, &'static str, Option<&'static str>),
    Cycle,
    Readd(&'static str, &'static str),
    Stop(bool),
    StopRacingSave(bool),
    StopCold,
    Compact,
    Quit,
    Relaunch,
    OlderBuildLeftItsState,
    KeychainLosesItsKeys,
    Legacy(&'static str),
    EnterPhrase(&'static str),
    CrashFromHere,
}

pub struct Scenario {
    pub name: &'static str,
    pub finding: &'static str,
    pub steps: Vec<Step>,
}

pub const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/store/fixtures");
pub const FIXTURE_ENTROPY: [u8; 32] = [9u8; 32];

pub fn seed_legacy(world: &World, shape: &str) {
    let dir = Path::new(FIXTURES).join(shape);
    let mut names: Vec<_> = std::fs::read_dir(&dir)
        .map(|entries| entries.filter_map(Result::ok).map(|e| e.path()).collect())
        .unwrap_or_default();
    names.sort();
    for path in names {
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if name == "sync.json"
            && let Ok(doc) = serde_json::from_slice::<serde_json::Value>(&bytes)
        {
            if let Some(device) = doc.get("deviceId").and_then(|d| d.as_str()) {
                world
                    .keychain
                    .lock()
                    .insert(device.to_owned(), FIXTURE_ENTROPY.to_vec());
            }
            let mark = doc
                .get("sessionMark")
                .and_then(|m| m.as_str())
                .map(str::to_owned);
            let profiles: Vec<String> = doc
                .get("profiles")
                .and_then(|p| p.as_object())
                .map(|p| p.keys().cloned().collect())
                .unwrap_or_default();
            world.session_edit(|s| {
                if let Some(mark) = mark {
                    s.mark = mark;
                }
                for profile in profiles {
                    s.profiles.entry(profile).or_default();
                }
            });
        }
        let _ =
            super::super::durable::write_atomic(world.fs.as_ref(), &world.data_dir, &name, &bytes);
    }
}

#[derive(Default)]
pub struct Outcome {
    pub boundaries: usize,
    pub runs: usize,
    pub broken: Vec<(usize, String, Broken)>,
}

impl Outcome {
    pub fn invariants(&self) -> BTreeSet<u8> {
        self.broken.iter().map(|(_, _, b)| b.invariant).collect()
    }

    pub fn first(&self) -> Option<String> {
        self.broken
            .first()
            .map(|(k, how, b)| format!("crash at {k} ({how}): {b}"))
    }
}

fn data_dir() -> PathBuf {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    PathBuf::from(format!("/ardia-data-{n}"))
}

fn run_steps(make: MakeDriver, world: &World, steps: &[Step]) -> (Box<dyn Driver>, usize) {
    let mut driver = make();
    let mut crash_from = 0;
    for step in steps {
        match step {
            Step::Launch => {
                driver.launch(world);
            }
            Step::TurnOn(folder) => driver.turn_on(world, folder),
            Step::Join(folder) => driver.join(world, folder),
            Step::AddProfile(profile, sync_id) => {
                world.user_creates_profile(profile);
                driver.add_profile(world, profile, sync_id);
            }
            Step::UserSets(profile, key, value) => world.user_sets(profile, key, *value),
            Step::UserDeletesProfile(profile) => world.user_deletes_profile(profile),
            Step::SessionRestoredWithout(profile) => world.session_edit(|s| {
                s.profiles.remove(*profile);
            }),
            Step::OtherWrites(scope, key, value) => world.other_device_writes(scope, key, *value),
            Step::Cycle => driver.cycle(world),
            Step::Readd(sync_id, profile) => driver.readd(world, sync_id, profile),
            Step::Stop(delete) => driver.stop(world, *delete),
            Step::StopRacingSave(delete) => driver.stop_racing_save(world, *delete),
            Step::StopCold => driver.stop_cold(world),
            Step::Compact => driver.compact(world),
            Step::Quit => driver.quit(world),
            Step::Relaunch => {
                driver.quit(world);
                driver = make();
                driver.launch(world);
            }
            Step::OlderBuildLeftItsState => driver.older_build_left_its_state(world),
            Step::KeychainLosesItsKeys => world.keychain_loses_every_key(),
            Step::Legacy(shape) => seed_legacy(world, shape),
            Step::EnterPhrase(folder) => driver.enter_phrase(world, folder),
            Step::CrashFromHere => crash_from = world.recorder.boundaries(),
        }
    }
    (driver, crash_from)
}

fn allowed(noted: &[Noted], k: usize) -> Vec<View> {
    let before = noted.iter().filter(|n| n.at <= k).map(|n| n.at).max();
    let after = noted.iter().filter(|n| n.at > k).map(|n| n.at).min();
    noted
        .iter()
        .filter(|n| Some(n.at) == before || Some(n.at) == after)
        .map(|n| n.view.clone())
        .collect()
}

fn without_bodies(view: &View) -> View {
    View {
        scopes: Default::default(),
        ..view.clone()
    }
}

fn store_reads_one_generation(world: &World) -> Result<(), Broken> {
    let root = world.data_dir.join(STORE_DIR);
    let current = world
        .fs
        .live_file(&root.join(CURRENT))
        .and_then(|b| decode_current(&b));
    let Some(current) = current else {
        return Ok(());
    };
    for op in world.recorder.log() {
        let Op::Read(path) = op else { continue };
        let Ok(rest) = path.strip_prefix(&root) else {
            continue;
        };
        let Some(first) = rest.components().next() else {
            continue;
        };
        if let Some(generation) = parse_gen_dir(&first.as_os_str().to_string_lossy())
            && generation != current
        {
            return Err(Broken::new(
                1,
                format!("read {} while CURRENT is g{current}", path.display()),
            ));
        }
    }
    Ok(())
}

struct Before<'a> {
    world: &'a World,
    noted: &'a [Noted],
    k: usize,
    lag: usize,
}

fn devices_ever(noted: &[Noted]) -> BTreeSet<String> {
    noted.iter().filter_map(|n| n.view.device.clone()).collect()
}

fn power_loss(make: MakeDriver, world: &World, when: &str) -> Result<(), Broken> {
    let lost = world.crashed_into(Variant::Durable, world.session.lock().clone());
    let mut again = make();
    match again.launch(&lost) {
        Launched::Paused(why) => Err(Broken::new(
            2,
            format!("a power loss {when} left sync paused: {why}"),
        )),
        Launched::Locked if !*world.key_lost.lock() => Err(Broken::new(
            6,
            format!("a power loss {when} brought sync back locked"),
        )),
        _ => Ok(()),
    }
}

fn violated(world: &World) -> Result<(), Broken> {
    match world.violations.lock().first() {
        Some(broken) => Err(broken.clone()),
        None => Ok(()),
    }
}

fn check(make: MakeDriver, before: &Before<'_>, after: &World, store: bool) -> Result<(), Broken> {
    violated(before.world)?;
    let checked = check_relaunch(make, before, after, store);
    violated(after)?;
    checked
}

fn check_relaunch(
    make: MakeDriver,
    before: &Before<'_>,
    after: &World,
    store: bool,
) -> Result<(), Broken> {
    let mut driver = make();
    let launched = driver.launch(after);
    if store {
        store_reads_one_generation(after)?;
    }
    let loaded = driver.loaded();
    match &launched {
        Launched::Paused(why) => {
            return Err(Broken::new(2, format!("sync paused at launch: {why}")));
        }
        Launched::Locked if *before.world.key_lost.lock() => return Ok(()),
        Launched::Locked => {
            return Err(Broken::new(
                6,
                "sync came back locked: its key is gone while sync is on",
            ));
        }
        _ => {}
    }
    let mut atomicity = None;
    let options = allowed(before.noted, before.k);
    if let Some(loaded) = &loaded
        && !options.is_empty()
    {
        let fits = options.iter().any(|o| o == loaded)
            || (loaded.scopes.is_empty()
                && options
                    .iter()
                    .any(|o| without_bodies(o) == without_bodies(loaded)));
        if !fits {
            atomicity = Some(Broken::new(
                2,
                format!(
                    "loaded {} that no step committed",
                    describe(loaded, &options)
                ),
            ));
        }
    }
    let after_launch = driver.view().unwrap_or_default();
    let earlier_devices = devices_ever(&before.world.noted.lock());
    for (scope, held) in &after_launch.scopes {
        for (key, origin) in &held.records {
            let Some(origin) = origin else { continue };
            let device = origin.rsplit_once('@').map_or("", |(_, d)| d);
            if device != "OTHER"
                && Some(device) != after_launch.device.as_deref()
                && earlier_devices.contains(device)
            {
                return Err(Broken::new(
                    9,
                    format!("{scope} {key} came from the earlier setup {device}"),
                ));
            }
        }
        if after_launch.enabled
            && scope.starts_with("p:")
            && !after_launch
                .links
                .iter()
                .any(|l| format!("p:{}", l.sync_id) == *scope)
        {
            return Err(Broken::new(7, format!("{scope} is held without a link")));
        }
    }
    let mut sync_ids = BTreeSet::new();
    for link in &after_launch.links {
        if !sync_ids.insert(link.sync_id.clone()) {
            return Err(Broken::new(7, format!("two links to {}", link.sync_id)));
        }
    }
    if after_launch.enabled {
        let session = after.session.lock().clone();
        for link in &after_launch.links {
            if !session.profiles.contains_key(&link.profile) || !link.enabled || link.sgen.is_none()
            {
                continue;
            }
            let scope = format!("p:{}", link.sync_id);
            match after_launch.scopes.get(&scope) {
                Some(held) if held.sgen == link.sgen => {}
                Some(held) => {
                    return Err(Broken::new(
                        7,
                        format!(
                            "{scope} is {:?} but its link names {:?}",
                            held.sgen, link.sgen
                        ),
                    ));
                }
                None => {
                    return Err(Broken::new(
                        7,
                        format!("{} exists here but {scope} was never saved", link.profile),
                    ));
                }
            }
        }
    }
    let ours = devices_ever(&before.world.noted.lock());
    let keychain: BTreeSet<String> = after.keychain.lock().keys().cloned().collect();
    for device in keychain.intersection(&ours) {
        if Some(device) != after_launch.device.as_ref() {
            return Err(Broken::new(
                8,
                format!("{device}'s key is still in the keychain after its setup ended"),
            ));
        }
    }
    let user_deleted: BTreeSet<String> = after
        .user_deleted
        .lock()
        .iter()
        .map(|(_, k)| k.clone())
        .collect();
    let explained = before
        .world
        .lag_explains(before.lag, &after.session.lock().clone());
    let profile_of = |scope: &str| {
        after_launch
            .links
            .iter()
            .find(|l| format!("p:{}", l.sync_id) == scope)
            .map(|l| l.profile.clone())
            .unwrap_or_default()
    };
    if store {
        power_loss(make, after, "right after the relaunch")?;
    }
    let vault_before = before.world.vault.lock().clone();
    driver.cycle(after);
    for published in after.published.lock().iter() {
        let latest = vault_before.latest(&published.scope, &published.key);
        if explained.contains(&(profile_of(&published.scope), published.key.clone())) {
            continue;
        }
        match &published.value {
            None => {
                let echo = latest.is_some_and(|op| op.value.is_none());
                let wanted =
                    user_deleted.contains(&published.key) && !before.world.live_has(&published.key);
                if !echo && !wanted {
                    return Err(Broken::new(
                        3,
                        format!(
                            "published a deletion of {} {} nobody made",
                            published.scope, published.key
                        ),
                    ));
                }
            }
            Some(_) => {
                let ours_deleted =
                    latest.is_some_and(|op| op.value.is_none() && op.device != "OTHER");
                if ours_deleted && !before.world.live_has(&published.key) {
                    return Err(Broken::new(
                        4,
                        format!(
                            "{} {} came back after its deletion was pushed",
                            published.scope, published.key
                        ),
                    ));
                }
            }
        }
    }
    let final_view = driver.view().unwrap_or_default();
    let mut marks: BTreeSet<String> = before
        .noted
        .iter()
        .chain(after.noted.lock().iter())
        .filter_map(|n| n.view.mark.clone())
        .collect();
    marks.insert("session-0".into());
    marks.extend(final_view.mark.clone());
    let session_mark = after.session.lock().mark.clone();
    if !marks.contains(&session_mark) {
        return Err(Broken::new(
            5,
            format!("the session holds mark {session_mark}, which no saved state held"),
        ));
    }
    for (scope, held) in &final_view.scopes {
        for (key, origin) in &held.records {
            let Some(origin) = origin else { continue };
            let device = origin.rsplit_once('@').map_or("", |(_, d)| d);
            if device != "OTHER"
                && Some(device) != final_view.device.as_deref()
                && ours.contains(device)
            {
                return Err(Broken::new(
                    9,
                    format!("{scope} {key} came from the earlier setup {device}"),
                ));
            }
        }
    }
    if store {
        power_loss(make, after, "after the first cycle")?;
    }
    driver.quit(after);
    if store {
        let again = after.crashed_into(Variant::Flushed, after.session.lock().clone());
        let mut second = make();
        second.launch(&again);
        if second.launch_effects().unwrap_or(0) > 0 {
            return Err(Broken::new(8, "a second launch ran effects again"));
        }
    }
    match atomicity {
        Some(broken) => Err(broken),
        None => Ok(()),
    }
}

fn first_difference(a: &View, b: &View) -> String {
    if a.enabled != b.enabled || a.device != b.device || a.setup != b.setup {
        return format!(
            "on/device/setup {:?}/{:?}/{:?} vs {:?}/{:?}/{:?}",
            a.enabled, a.device, a.setup, b.enabled, b.device, b.setup
        );
    }
    if a.mark != b.mark {
        return format!("mark {:?} vs {:?}", a.mark, b.mark);
    }
    if a.links != b.links {
        return format!("links {:?} vs {:?}", a.links, b.links);
    }
    for (name, scope) in &a.scopes {
        match b.scopes.get(name) {
            None => return format!("{name} only on disk"),
            Some(other) if other != scope => {
                return format!("{name}: {scope:?} vs {other:?}");
            }
            _ => {}
        }
    }
    format!(
        "scopes {:?} vs {:?}",
        a.scopes.keys().collect::<Vec<_>>(),
        b.scopes.keys().collect::<Vec<_>>()
    )
}

fn describe(loaded: &View, options: &[View]) -> String {
    if std::env::var_os("W81_DIFF").is_some()
        && let Some(last) = options.last()
    {
        return first_difference(loaded, last);
    }
    let short = |v: &View| {
        format!(
            "on={} dev={:?} links={} scopes={:?} mark={:?}",
            v.enabled,
            v.device,
            v.links.len(),
            v.scopes
                .iter()
                .map(|(n, s)| format!(
                    "{n}:{}r/{}b{}",
                    s.records.len(),
                    s.base.len(),
                    if s.rebasing { "R" } else { "" }
                ))
                .collect::<Vec<_>>(),
            v.mark
        )
    };
    format!(
        "[{}] vs [{}]",
        short(loaded),
        options.iter().map(short).collect::<Vec<_>>().join(" | ")
    )
}

pub fn crash_everywhere(
    scenario: &Scenario,
    make: MakeDriver,
    store: bool,
    limit: Option<usize>,
) -> Outcome {
    crash_everywhere_with(scenario, make, store, limit, true)
}

pub fn crash_everywhere_with(
    scenario: &Scenario,
    make: MakeDriver,
    store: bool,
    limit: Option<usize>,
    same_ids: bool,
) -> Outcome {
    let reference = World::new(&data_dir());
    let (_, crash_from) = run_steps(make, &reference, &scenario.steps);
    let total = reference.recorder.boundaries();
    let noted = reference.noted.lock().clone();
    let mut outcome = Outcome {
        boundaries: total - crash_from,
        ..Outcome::default()
    };
    let noted = if same_ids { noted } else { Vec::new() };
    for k in crash_from..=total {
        let world = World::new(&data_dir());
        world.recorder.crash_at(k);
        let _ = run_steps(make, &world, &scenario.steps);
        let mut variants = world.fs.variants();
        if !store {
            variants.retain(|v| *v != Variant::TornLast);
        }
        for variant in variants {
            for (lag, session) in world.session_lags() {
                outcome.runs += 1;
                let after = world.crashed_into(variant, session);
                let before = Before {
                    world: &world,
                    noted: &noted,
                    k,
                    lag,
                };
                if let Err(broken) = check(make, &before, &after, store) {
                    outcome.broken.push((k, format!("{variant:?}"), broken));
                    if limit.is_some_and(|l| outcome.broken.len() >= l) {
                        return outcome;
                    }
                }
            }
        }
    }
    outcome
}

const UNSUPPORTED_RUN: usize = 6;

#[derive(Clone, Copy, Debug)]
enum Fault {
    Io,
    Unsupported,
    Lookup,
}

pub fn fail_everywhere(scenario: &Scenario, make: MakeDriver, store: bool) -> Outcome {
    let reference = World::new(&data_dir());
    let (_, crash_from) = run_steps(make, &reference, &scenario.steps);
    let total = reference.recorder.boundaries();
    let mut outcome = Outcome {
        boundaries: total - crash_from,
        ..Outcome::default()
    };
    let kinds: &[Fault] = if store {
        &[Fault::Io, Fault::Unsupported, Fault::Lookup]
    } else {
        &[Fault::Io]
    };
    for (k, fault) in (crash_from..total).flat_map(|k| kinds.iter().map(move |f| (k, *f))) {
        let world = World::new(&data_dir());
        match fault {
            Fault::Io => world.recorder.fail_at(k),
            Fault::Unsupported => {
                for at in k..k + UNSUPPORTED_RUN {
                    world.recorder.unsupported_at(at);
                }
            }
            Fault::Lookup => {
                world.recorder.lookups_fail_from(k);
                world.recorder.fail_at(k);
            }
        }
        let (driver, _) = run_steps(make, &world, &scenario.steps);
        outcome.runs += 1;
        let memory = driver.view();
        let mut reread = make();
        let image = world.crashed_into(Variant::Flushed, world.session.lock().clone());
        reread.launch(&image);
        if store
            && let (Some(memory), Some(disk)) = (memory, reread.loaded())
            && memory != disk
            && !(memory.scopes.is_empty() && without_bodies(&memory) == without_bodies(&disk))
        {
            outcome.broken.push((
                k,
                format!("{fault:?}"),
                Broken::new(
                    2,
                    format!(
                        "memory differs from disk after {:?} failed: {}",
                        world.recorder.failed(),
                        describe(&disk, &[memory])
                    ),
                ),
            ));
            continue;
        }
        let noted = world.noted.lock().clone();
        let before = Before {
            world: &world,
            noted: &noted,
            k: usize::MAX,
            lag: usize::MAX,
        };
        let images: &[Variant] = if store {
            &[Variant::Flushed, Variant::Durable]
        } else {
            &[Variant::Flushed]
        };
        for variant in images {
            let after = world.crashed_into(*variant, world.session.lock().clone());
            if let Err(broken) = check(make, &before, &after, store) {
                if broken.invariant == 2 {
                    continue;
                }
                outcome
                    .broken
                    .push((k, format!("{fault:?} then {variant:?}"), broken));
                break;
            }
        }
    }
    outcome
}

pub fn root() -> &'static Path {
    Path::new("/ardia-data")
}
