use super::*;

impl Vault {
    pub(super) fn too_much_at_once(
        &self,
        folder: &Folder,
        files: &[(String, String)],
        most: u64,
    ) -> bool {
        if most == u64::MAX || files.len() < 2 {
            return false;
        }
        let size = |name: &str| folder.regular_size(name).ok().flatten().unwrap_or(0);
        files.iter().map(|(_, name)| size(name)).sum::<u64>() > most
    }

    pub(super) fn read_one(
        &self,
        folder: &Folder,
        directory: &Path,
        scope_tag: &str,
        id: &str,
        name: &str,
    ) -> FileReadOutcome {
        #[cfg(test)]
        if TIMED_OUT_READS.lock().contains(id) {
            return FileReadOutcome::TimedOut;
        }
        let path = directory.join(name);
        let snapshot = || Snapshot::of(folder, name);
        let as_read = snapshot();
        let modified = folder.regular_modified(name).ok().flatten();
        let data = if modified.is_none() {
            None
        } else {
            match file_coordination::read(&path, || folder.read_bounded(name, self.sealed_limit)) {
                Err(file_coordination::CoordinationError::TimedOut) => {
                    return FileReadOutcome::TimedOut;
                }
                Err(_) => None,
                Ok(read) => read.ok().flatten(),
            }
        };
        let was_read = data.is_some();
        let opened = data.and_then(|data| self.keys.open(&data, scope_tag, id).ok());
        match opened.and_then(|plain| hide_legacy_passwords(plain.as_slice(), &self.keys)) {
            Some(payload) => FileReadOutcome::Opened(id.to_owned(), payload),
            None => {
                let modified = folder.regular_modified(name).ok().flatten().or(modified);
                let rejected = as_read.filter(|seen| was_read && snapshot() == Some(*seen));
                FileReadOutcome::Damaged(id.to_owned(), age_ms(modified), rejected)
            }
        }
    }

    pub(super) fn read_again(
        &self,
        scope: &str,
        ids: &[String],
    ) -> Result<Vec<(String, String)>, TransportError> {
        let scope_tag = self.keys.scope_tag(scope);
        let directory = self.chain_path().join(&scope_tag);
        let folder = match self.open_scope(&scope_tag) {
            Ok(folder) => folder,
            Err(_) if !self.chain_exists() => return Err(TransportError::ChainMissing),
            Err(problem) => return Err(TransportError::Unreadable(problem.to_string())),
        };
        let timed_out =
            |outcome: &Option<FileReadOutcome>| matches!(outcome, Some(FileReadOutcome::TimedOut));
        let read = |ids: &[String]| {
            crate::vault_parallel::map_parallel_until(
                ids,
                PARALLEL_DECRYPT_THRESHOLD,
                MAX_DECRYPT_WORKERS,
                |id| {
                    let name = vault::file_name(id);
                    if self.ubiquity.downloading(&directory.join(&name)) {
                        return None;
                    }
                    Some(self.read_one(&folder, &directory, &scope_tag, id, &name))
                },
                timed_out,
            )
        };
        let opened = |outcomes: Vec<Option<FileReadOutcome>>| {
            outcomes
                .into_iter()
                .flatten()
                .filter_map(|outcome| match outcome {
                    FileReadOutcome::Opened(id, payload) => Some((id, payload)),
                    _ => None,
                })
        };
        let outcomes = read(ids);
        let again = outcomes.iter().any(timed_out);
        let mut files: Vec<(String, String)> = opened(outcomes).collect();
        if again {
            let there: HashSet<&String> = files.iter().map(|(id, _)| id).collect();
            let left = ids.iter().filter(|id| !there.contains(id)).cloned();
            let left: Vec<String> = left.collect();
            files.extend(opened(read(&left)));
        }
        if files.len() < ids.len() {
            log::warn!("[sync] a new sync file can't be read any more, so the next round goes on");
        }
        self.chain_checked(files)
    }
}

#[cfg(test)]
#[path = "parts_tests.rs"]
mod tests;
