use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicUsize;
use std::sync::mpsc::channel;

use state::sync_engine::sync_core::SyncKeys;

use super::*;
use crate::vault::PlainFolders;

const GIVE_UP: Duration = Duration::from_secs(60);
const SCOPE: &str = "app";

pub(crate) fn files_in(folder: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut found = BTreeMap::new();
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(files_in(&path));
            found.insert(path, None);
        } else if path
            .extension()
            .is_some_and(|kind| kind == "nns" || kind == "icloud")
        {
            let bytes = std::fs::read(&path).unwrap();
            found.insert(path, Some(bytes));
        }
    }
    found
}

struct World {
    dir: tempfile::TempDir,
    keys: Arc<SyncKeys>,
    ids: Vec<String>,
    quitting: Arc<AtomicBool>,
    patience: Arc<FolderPatience>,
}

impl World {
    fn new(files: usize) -> World {
        let quitting = Arc::new(AtomicBool::new(false));
        let mut world = World {
            dir: tempfile::tempdir().unwrap(),
            keys: Arc::new(SyncKeys::new(&[7; 32])),
            ids: Vec::new(),
            patience: FolderPatience::new(Arc::clone(&quitting)),
            quitting,
        };
        world.patience.wait_at_quit(Duration::ZERO);
        let folder = world.folder();
        folder.create_chain().unwrap();
        world.ids = (0..files)
            .map(|n| folder.write(SCOPE, &format!("{{\"n\":{n}}}")).unwrap())
            .collect();
        let scope = folder.chain_path().join(world.keys.scope_tag(SCOPE));
        for id in &world.ids {
            std::fs::write(scope.join(format!(".{id}.nns.icloud")), b"").unwrap();
        }
        world
    }

    fn folder(&self) -> SyncFolder {
        let vault = Vault::new(self.dir.path(), self.keys.clone(), Arc::new(PlainFolders));
        SyncFolder::new(vault, &self.patience)
    }
}

type Work = fn(&World) -> Result<(), TransportError>;

fn writes(world: &World) -> Result<(), TransportError> {
    world.folder().write(SCOPE, "{\"new\":true}").map(drop)
}

fn removes(world: &World) -> Result<(), TransportError> {
    world.folder().remove(SCOPE, &world.ids)
}

fn moments_of(files: usize, work: Work) -> usize {
    let world = World::new(files);
    let before = files_in(world.dir.path());
    let counted = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&counted);
    *world.patience.at_change.lock() = Some(Arc::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
    }));
    assert_eq!(work(&world), Ok(()));
    assert_ne!(files_in(world.dir.path()), before);
    counted.load(Ordering::SeqCst)
}

#[test]
fn an_access_left_at_any_moment_never_touches_the_folder_again() {
    let cases: [(usize, Work, usize); 4] = [
        (0, writes, 4),
        (2, writes, 4),
        (1, removes, 2),
        (3, removes, 6),
    ];
    for (files, work, at_least) in cases {
        let moments = moments_of(files, work);
        assert!(moments >= at_least, "{moments} moments of {files} files");
        for held_at in 0..moments {
            let world = World::new(files);
            let (reach, reached) = channel();
            let (release, released) = channel::<()>();
            let (reach, released) = (Mutex::new(reach), Mutex::new(released));
            let (nth, quitting) = (AtomicUsize::new(0), Arc::clone(&world.quitting));
            *world.patience.at_change.lock() = Some(Arc::new(move || {
                if nth.fetch_add(1, Ordering::SeqCst) == held_at {
                    quitting.store(true, Ordering::Release);
                    let _ = reach.lock().send(());
                    let _ = released.lock().recv();
                }
            }));
            let case = format!("moment {held_at} of {moments} with {files} files");
            assert_eq!(work(&world), Err(TransportError::Cancelled), "{case}");
            reached.recv_timeout(GIVE_UP).expect(&case);
            let left = files_in(world.dir.path());
            release.send(()).unwrap();
            let limit = Instant::now() + GIVE_UP;
            while world.patience.accesses.load(Ordering::SeqCst) > 0 {
                assert!(Instant::now() < limit, "{case}: the access never ended");
                std::thread::sleep(Duration::from_millis(1));
            }
            assert_eq!(files_in(world.dir.path()), left, "{case}");
        }
    }
}
