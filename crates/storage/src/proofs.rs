use crate::mailbox::{Sequenced, fresh};
use crate::recovery::{Artifact, DiskView, LegacySource, MigrationStep, Plan, plan};

#[derive(Clone, Copy, Debug, PartialEq)]
struct Model {
    window: u64,
    applied: u64,
}

impl Model {
    fn apply_batch(&mut self, batch: &[Sequenced<u64>]) {
        for entry in batch {
            if fresh(entry.seq, self.applied) {
                self.window = entry.delta;
                self.applied = entry.seq;
            }
        }
    }
}

#[kani::proof]
#[kani::unwind(5)]
fn stale_sequences_never_overwrite() {
    let applied: u64 = kani::any();
    let seq: u64 = kani::any();
    let mut model = Model { window: 5, applied };
    let before = model;
    model.apply_batch(&[Sequenced {
        seq,
        origin: seq,
        delta: 3,
    }]);
    if seq <= applied {
        assert_eq!(model, before);
    } else {
        assert_eq!(model.applied, seq);
        assert_eq!(model.window, 3);
    }
}

fn any_artifact() -> Artifact {
    match kani::any_where(|c: &u8| *c < 3) {
        0 => Artifact::Absent,
        1 => Artifact::Corrupt,
        _ => Artifact::Valid,
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Disk {
    database: (Artifact, u8),
    legacy: (Artifact, u8),
    backup: (Artifact, u8),
}

impl Disk {
    fn view(&self) -> DiskView {
        DiskView {
            database: self.database.0,
            legacy: self.legacy.0,
            backup: self.backup.0,
            quarantined: false,
        }
    }

    fn recover(&self) -> Option<u8> {
        match plan(self.view()) {
            Plan::OpenDatabase => Some(self.database.1),
            Plan::Migrate {
                from: LegacySource::Primary,
                ..
            } => Some(self.legacy.1),
            Plan::Migrate {
                from: LegacySource::Backup,
                ..
            } => Some(self.backup.1),
            Plan::Fresh | Plan::Unrecoverable => None,
        }
    }
}

#[kani::proof]
#[kani::unwind(10)]
fn interrupted_migration_recovers_the_original_session() {
    let session: u8 = kani::any();
    let stale: u8 = kani::any();
    let mut disk = Disk {
        database: (Artifact::Absent, 0),
        legacy: (Artifact::Valid, session),
        backup: (any_artifact(), stale),
    };
    let crash_at: usize = kani::any_where(|k: &usize| *k <= MigrationStep::ALL.len());
    for (index, step) in MigrationStep::ALL.iter().enumerate() {
        if index == crash_at {
            break;
        }
        match step {
            MigrationStep::WriteBackup => disk.backup = (Artifact::Valid, session),
            MigrationStep::Publish => disk.database = (Artifact::Valid, session),
            _ => {}
        }
    }
    assert_eq!(disk.recover(), Some(session));
    let published = crash_at == MigrationStep::ALL.len();
    if published {
        assert_eq!(plan(disk.view()), Plan::OpenDatabase);
        let mut rotted = disk;
        rotted.database.0 = Artifact::Corrupt;
        if kani::any() {
            rotted.legacy.0 = Artifact::Corrupt;
        }
        assert_eq!(rotted.recover(), Some(session));
    }
}

#[kani::proof]
fn recovery_never_starts_empty_while_a_copy_is_readable() {
    let view = DiskView {
        database: any_artifact(),
        legacy: any_artifact(),
        backup: any_artifact(),
        quarantined: kani::any(),
    };
    let decided = plan(view);
    let readable = view.database == Artifact::Valid
        || view.legacy == Artifact::Valid
        || view.backup == Artifact::Valid;
    if readable {
        assert!(!matches!(decided, Plan::Fresh | Plan::Unrecoverable));
    }
    if decided == Plan::Fresh {
        assert!(view.database == Artifact::Absent);
        assert!(view.legacy == Artifact::Absent && view.backup == Artifact::Absent);
        assert!(!view.quarantined);
    }
    let quarantines = matches!(
        decided,
        Plan::Migrate {
            quarantine: true,
            ..
        }
    );
    if quarantines {
        assert!(view.database == Artifact::Corrupt);
        assert!(view.legacy == Artifact::Valid || view.backup == Artifact::Valid);
    }
    if view.database == Artifact::Corrupt && !readable {
        assert_eq!(decided, Plan::Unrecoverable);
    }
}
