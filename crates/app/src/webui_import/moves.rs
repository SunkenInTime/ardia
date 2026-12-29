use std::path::{Path, PathBuf};

use super::{Earlier, Failure, Hook, Imported, SESSION, invalid, there};
use crate::sync_engine::store::durable::{Durable, RealFs, write_atomic};

pub(super) fn real_sealed_folders(earlier: &Earlier, data_dir: &Path) -> std::io::Result<()> {
    for folder in earlier.sealed {
        let at = data_dir.join(folder);
        if there(&at)? && !crate::adopt::real_dir(&at)? {
            return Err(invalid(format!("{} isn't a real folder", at.display())));
        }
    }
    Ok(())
}

const MADE: &str = "made";
const MOVED_FROM: &str = "moved from";
const MOVED_TO: &str = "moved to";
const SYNCED: &str = "synced";
const SETTLED: &str = "settled";

#[cfg(test)]
thread_local! {
    pub(super) static STEPS: std::cell::RefCell<Vec<(&'static str, PathBuf)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
fn note(step: &'static str, folder: &Path) {
    STEPS.with_borrow_mut(|steps| steps.push((step, folder.to_path_buf())));
}

#[cfg(not(test))]
fn note(_: &'static str, _: &Path) {}

fn sync(folder: &Path) -> std::io::Result<()> {
    RealFs.fsync_dir(folder)?;
    note(SYNCED, folder);
    Ok(())
}

fn make(folder: &Path) -> std::io::Result<()> {
    if !crate::adopt::real_dir(folder)? {
        std::fs::create_dir(folder)?;
        note(MADE, folder);
    }
    Ok(())
}

pub(super) fn sync_folders(earlier: &Earlier, root: &Path) -> std::io::Result<()> {
    for folder in earlier.sealed {
        let at = root.join(folder);
        if crate::adopt::real_dir(&at)? {
            sync(&at)?;
        }
    }
    sync(root)
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Moves {
    pub(super) stamp: u64,
    pub(super) files: Vec<String>,
    pub(super) in_the_way: Vec<String>,
    pub(super) undoable: bool,
    #[serde(default)]
    pub(super) originals_aside: bool,
    #[serde(skip)]
    pub(super) unsaved: bool,
}

type Next<'a> = &'a mut dyn FnMut() -> std::io::Result<()>;

fn carry(from: &Path, to: &Path, name: &str, next: Next<'_>) -> std::io::Result<()> {
    next()?;
    if there(&to.join(name))? {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            format!("{} is already there", to.join(name).display()),
        ));
    }
    if let Some((folder, _)) = name.split_once('/') {
        make(&to.join(folder))?;
        sync(to)?;
    }
    std::fs::rename(from.join(name), to.join(name))?;
    note(MOVED_FROM, &from.join(name));
    note(MOVED_TO, &to.join(name));
    Ok(())
}

impl Moves {
    pub(super) fn save(&self, earlier: &Earlier, data_dir: &Path) -> std::io::Result<()> {
        let bytes = serde_json::to_vec_pretty(self)?;
        write_atomic(&RealFs, data_dir, earlier.moving, &bytes)?;
        sync(data_dir)
    }

    pub(super) fn read(earlier: &Earlier, data_dir: &Path) -> std::io::Result<Option<Moves>> {
        use std::io::ErrorKind::{InvalidData, NotFound};
        let bytes = match crate::adopt::read_regular(data_dir, earlier.moving) {
            Ok(bytes) => bytes,
            Err(problem) if matches!(problem.kind(), NotFound | InvalidData) => return Ok(None),
            Err(problem) => return Err(problem),
        };
        let moves: Option<Moves> = serde_json::from_slice(&bytes).ok();
        Ok(moves.filter(|moves| {
            moves.files.iter().any(|name| name == SESSION)
                && moves.files.iter().all(|name| earlier.places(name))
                && moves
                    .in_the_way
                    .iter()
                    .all(|name| moves.files.contains(name))
        }))
    }

    fn folders(&self, earlier: &Earlier, data_dir: &Path) -> std::io::Result<[PathBuf; 2]> {
        let staging = data_dir.join(earlier.staging);
        let aside = data_dir.join(self.kept_aside(earlier));
        if there(&aside)? {
            crate::adopt::backups_folder(data_dir)?;
        }
        real_sealed_folders(earlier, data_dir)?;
        for root in [&staging, &aside] {
            if there(root)? && !crate::adopt::real_dir(root)? {
                return Err(invalid(format!("{} isn't a real folder", root.display())));
            }
            real_sealed_folders(earlier, root)?;
        }
        for name in &self.in_the_way {
            let can_be_here = !self.originals_aside || there(&staging.join(name))?;
            if !there(&aside.join(name))? && !(can_be_here && there(&data_dir.join(name))?) {
                return Err(invalid(format!(
                    "an original can't be found (put back {})",
                    aside.join(name).display()
                )));
            }
        }
        Ok([staging, aside])
    }

    fn record(
        &mut self,
        earlier: &Earlier,
        data_dir: &Path,
        originals_aside: bool,
        next: Next<'_>,
    ) -> std::io::Result<()> {
        if self.originals_aside == originals_aside && !self.unsaved {
            return Ok(());
        }
        next()?;
        self.originals_aside = originals_aside;
        self.unsaved = true;
        self.save(earlier, data_dir)?;
        next()?;
        self.unsaved = false;
        Ok(())
    }

    fn imported(
        &self,
        data_dir: &Path,
        [staging, aside]: &[PathBuf; 2],
        name: &String,
    ) -> std::io::Result<bool> {
        Ok(!there(&staging.join(name))?
            && there(&data_dir.join(name))?
            && (!self.in_the_way.contains(name) || there(&aside.join(name))?))
    }

    pub(super) fn whole(&self, earlier: &Earlier, data_dir: &Path) -> std::io::Result<bool> {
        let folders = self.folders(earlier, data_dir)?;
        let file = |path: PathBuf| crate::adopt::regular_file(&path);
        for name in &self.files {
            if !file(folders[0].join(name))?
                && !(self.imported(data_dir, &folders, name)? && file(data_dir.join(name))?)
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub(super) fn undo(
        &mut self,
        earlier: &Earlier,
        data_dir: &Path,
        next: Next<'_>,
    ) -> std::io::Result<()> {
        self.put_back(earlier, data_dir, next)?;
        let staging = data_dir.join(earlier.staging);
        let copies = data_dir.join(format!("{}-copies", self.kept_aside(earlier)));
        let kept = crate::adopt::backups_folder(data_dir).and_then(|(backups, made)| {
            if made {
                note(MADE, &backups);
            }
            sync(data_dir)?;
            std::fs::rename(&staging, &copies)?;
            note(MOVED_FROM, &staging);
            note(MOVED_TO, &copies);
            sync(&backups)?;
            sync(data_dir)
        });
        if let Err(problem) = kept {
            log::warn!(
                "the import's copies may still be in {}: {problem}",
                staging.display()
            );
        }
        Ok(())
    }

    fn kept_aside(&self, earlier: &Earlier) -> String {
        format!(
            "{}/{}{}",
            crate::adopt::BACKUPS_DIR,
            earlier.kept_aside,
            self.stamp
        )
    }

    pub(super) fn run(
        mut self,
        earlier: &Earlier,
        data_dir: &Path,
        resumed: bool,
        hook: Hook<'_>,
    ) -> Result<Imported, Failure> {
        let mut step = 0;
        let mut next = || {
            step += 1;
            hook(step)
        };
        let finished = self.finish(earlier, data_dir, &mut next);
        let undone = finished.is_err()
            && !earlier.has_valid_marker(data_dir)
            && self.undoable
            && match resumed {
                true => self.undo(earlier, data_dir, &mut next).is_ok(),
                false => self.put_back(earlier, data_dir, &mut next).is_ok(),
            };
        let staging = data_dir.join(earlier.staging);
        let result = match finished {
            Err(problem) if undone && resumed => return Err(Failure::Untouched(problem)),
            Err(problem) if undone => Err(Failure::Untouched(problem)),
            Err(problem) if !earlier.has_valid_marker(data_dir) => {
                return Err(Failure::Unfinished(problem));
            }
            _ => Ok(Imported::Done {
                files: self.files.len(),
                kept_aside: (!self.in_the_way.is_empty())
                    .then(|| data_dir.join(self.kept_aside(earlier))),
            }),
        };
        let _ = std::fs::remove_dir_all(&staging);
        result
    }

    fn finish(
        &mut self,
        earlier: &Earlier,
        data_dir: &Path,
        next: Next<'_>,
    ) -> std::io::Result<()> {
        let [staging, aside] = self.folders(earlier, data_dir)?;
        if !self.in_the_way.is_empty() {
            let (backups, made) = crate::adopt::backups_folder(data_dir)?;
            if made {
                note(MADE, &backups);
            }
            make(&aside)?;
            sync(&backups)?;
            sync(data_dir)?;
            for name in self.in_the_way.clone() {
                if there(&staging.join(&name))? && !there(&aside.join(&name))? {
                    self.record(earlier, data_dir, false, next)?;
                    carry(data_dir, &aside, &name, next)?;
                }
            }
            sync_folders(earlier, &aside)?;
            self.record(earlier, data_dir, true, next)?;
        }
        for name in &self.files {
            if there(&staging.join(name))? {
                carry(&staging, data_dir, name, next)?;
            }
        }
        sync_folders(earlier, data_dir)?;
        let marker = serde_json::json!({
            "version": 1,
            "importedAt": self.stamp,
            "files": self.files,
            "keptAside": (!self.in_the_way.is_empty()).then(|| self.kept_aside(earlier)),
            "app": crate::cli::current_app_version(),
        });
        next()?;
        write_atomic(
            &RealFs,
            data_dir,
            earlier.marker,
            &serde_json::to_vec_pretty(&marker)?,
        )?;
        note(SETTLED, data_dir);
        std::fs::remove_file(data_dir.join(earlier.moving))?;
        next()
    }

    fn put_back(
        &mut self,
        earlier: &Earlier,
        data_dir: &Path,
        next: Next<'_>,
    ) -> std::io::Result<()> {
        let folders = self.folders(earlier, data_dir)?;
        let [staging, aside] = &folders;
        make(staging)?;
        sync(data_dir)?;
        for name in &self.files {
            if self.imported(data_dir, &folders, name)? {
                carry(data_dir, staging, name, next)?;
            }
        }
        sync_folders(earlier, staging)?;
        sync_folders(earlier, data_dir)?;
        let mut lost_a_copy = false;
        for name in &self.in_the_way {
            lost_a_copy |= !there(&staging.join(name))?;
        }
        if let Err(problem) = self.record(earlier, data_dir, false, next)
            && lost_a_copy
        {
            return Err(problem);
        }
        for name in &self.in_the_way {
            if there(&aside.join(name))? && !there(&data_dir.join(name))? {
                carry(aside, data_dir, name, next)?;
            }
        }
        sync_folders(earlier, data_dir)?;
        next()?;
        std::fs::remove_file(data_dir.join(earlier.moving))?;
        note(SETTLED, data_dir);
        sync(data_dir)?;
        for folder in earlier.sealed {
            let _ = std::fs::remove_dir(aside.join(folder));
        }
        let _ = std::fs::remove_dir(aside);
        Ok(())
    }
}
