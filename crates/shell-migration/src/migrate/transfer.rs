use super::*;

impl Migration<'_> {
    pub(super) fn commit(
        &mut self,
        dir: &Dir,
        staged: fsafe::Staged,
        name: &str,
    ) -> io::Result<()> {
        self.commits += 1;
        if self.faults.fail_at_commit == Some(self.commits) {
            dir.abandon(staged);
            return Err(io::Error::other("stopped before a rename"));
        }
        dir.commit(staged, name)
    }

    fn write(&mut self, dir: &Dir, name: &str, bytes: &[u8]) -> io::Result<()> {
        let staged = dir.stage(bytes)?;
        self.commit(dir, staged, name)
    }

    fn keep_aside(&mut self, kept_parts: &[&str], name: &str, bytes: &[u8]) -> io::Result<()> {
        let mut parts = vec![names::KEPT_FOLDER];
        parts.extend_from_slice(kept_parts);
        let kept = self
            .webui
            .folder(&parts, true)?
            .ok_or_else(|| fsafe::unsafe_path(parts.join("/").into()))?;
        let target = match kept.read(name, DOCUMENT_LIMIT)? {
            Fetched::Missing => name.to_string(),
            Fetched::Data(earlier) if earlier.as_slice() == bytes => return Ok(()),
            _ => {
                let tag = content_tag(bytes);
                let mut found = None;
                for round in 0..64u32 {
                    let candidate = if round == 0 {
                        kept_name(name, &tag)
                    } else {
                        kept_name(name, &format!("{}-{round}", &tag[..tag.len().min(12)]))
                    };
                    match kept.read(&candidate, DOCUMENT_LIMIT)? {
                        Fetched::Missing => {
                            found = Some(candidate);
                            break;
                        }
                        Fetched::Data(earlier) if earlier.as_slice() == bytes => return Ok(()),
                        _ => {}
                    }
                }
                found.ok_or_else(|| io::Error::other("no free name to keep a pilot copy under"))?
            }
        };
        self.write(&kept, &target, bytes)?;
        self.counts.kept_aside += 1;
        Ok(())
    }

    fn place(
        &mut self,
        parts: &[&str],
        name: &str,
        bytes: &[u8],
        same: &dyn Fn(&[u8]) -> bool,
    ) -> io::Result<Placed> {
        let dir = self
            .webui
            .folder(parts, true)?
            .ok_or_else(|| fsafe::unsafe_path(parts.join("/").into()))?;
        match dir.read(name, DOCUMENT_LIMIT)? {
            Fetched::Missing => {}
            Fetched::Data(existing) if same(&existing) => {
                self.counts.unchanged += 1;
                return Ok(Placed::Unchanged);
            }
            Fetched::Data(existing) => self.keep_aside(parts, name, &existing)?,
            Fetched::Link => {
                self.counts.skipped_links += 1;
                return Ok(Placed::Skipped);
            }
            Fetched::NotRegular | Fetched::HardLinked | Fetched::TooLarge => {
                self.counts.skipped_invalid += 1;
                return Ok(Placed::Skipped);
            }
        }
        self.write(&dir, name, bytes)?;
        Ok(Placed::Written)
    }

    fn skip(&mut self, fetched: &Fetched) {
        match fetched {
            Fetched::Link => self.counts.skipped_links += 1,
            Fetched::TooLarge => self.counts.skipped_too_large += 1,
            Fetched::NotRegular | Fetched::HardLinked => self.counts.skipped_invalid += 1,
            Fetched::Missing | Fetched::Data(_) => {}
        }
    }

    fn source_folder(&mut self, root: &Root, parts: &[&str]) -> io::Result<Option<Dir>> {
        let Some((last, above)) = parts.split_last() else {
            return root.folder(&[], false);
        };
        let Some(parent) = root.folder(above, false)? else {
            return Ok(None);
        };
        match parent.entry(last)? {
            Entry::Directory => parent.child(last, false),
            Entry::Missing => Ok(None),
            Entry::Link => {
                self.counts.skipped_links += 1;
                Ok(None)
            }
            Entry::File | Entry::Other => {
                self.counts.skipped_invalid += 1;
                Ok(None)
            }
        }
    }

    fn copy_folder(
        &mut self,
        root: &Root,
        source_parts: &[&str],
        parts: &[&str],
        limit: u64,
        accept: &dyn Fn(&str) -> bool,
        counted: &dyn Fn(&mut Counts, &str),
    ) -> io::Result<()> {
        let Some(source) = self.source_folder(root, source_parts)? else {
            return Ok(());
        };
        let mut seen = BTreeSet::new();
        for name in source.list()? {
            if !accept(&name) || matches!(source.entry(&name)?, Entry::Directory) {
                continue;
            }
            if !seen.insert(names::folded(&name)) {
                self.counts.skipped_case_clash += 1;
                continue;
            }
            match source.read(&name, limit)? {
                Fetched::Data(bytes) => {
                    match self.place(parts, &name, &bytes, &|existing| {
                        existing == bytes.as_slice()
                    })? {
                        Placed::Written | Placed::Unchanged => counted(&mut self.counts, &name),
                        Placed::Skipped => {}
                    }
                }
                other => self.skip(&other),
            }
        }
        Ok(())
    }

    fn documents(&mut self) -> io::Result<()> {
        let Some(root) = self.rnw_data else {
            return Ok(());
        };
        self.copy_folder(
            root,
            &[],
            &[],
            DOCUMENT_LIMIT,
            &names::document_name,
            &|counts, name| {
                if name.eq_ignore_ascii_case(names::PLACEMENT_NAME) {
                    counts.placement += 1;
                } else {
                    counts.documents += 1;
                }
            },
        )
    }

    fn config(&mut self) -> io::Result<()> {
        let Some(root) = self.rnw_config else {
            return Ok(());
        };
        let is_config = |name: &str| names::CONFIG_FILES.contains(&name);
        let count = |counts: &mut Counts, _: &str| counts.config_files += 1;
        self.copy_folder(
            root,
            &[],
            &[names::CONFIG_FOLDER],
            CONFIG_LIMIT,
            &is_config,
            &count,
        )?;
        self.copy_folder(
            root,
            &[names::THEMES_FOLDER],
            &[names::CONFIG_FOLDER, names::THEMES_FOLDER],
            CONFIG_LIMIT,
            &names::theme_file_name,
            &count,
        )
    }

    fn sync_keys(&mut self) -> io::Result<()> {
        let Some(root) = self.rnw_data else {
            return Ok(());
        };
        let Some(source) = self.source_folder(root, &[names::SYNC_FOLDER])? else {
            return Ok(());
        };
        let mut seen = BTreeSet::new();
        for name in source.list()? {
            let Some(account) = names::sync_key_account(&name) else {
                continue;
            };
            let bytes = match source.read(&name, SYNC_KEY_LIMIT)? {
                Fetched::Data(bytes) => bytes,
                other => {
                    self.skip(&other);
                    continue;
                }
            };
            let purpose = names::sync_purpose(account, self.layout.test_instance);
            let opens = self
                .sealer
                .open(&bytes, &purpose)
                .is_some_and(|plain| plain.len() == SYNC_KEY_BYTES);
            if !opens {
                self.counts.sync_keys_unreadable += 1;
                continue;
            }
            let target = names::webui_sync_key_file(account);
            if !seen.insert(target.clone()) {
                self.counts.skipped_case_clash += 1;
                continue;
            }
            match self.place(&[names::SYNC_FOLDER], &target, &bytes, &|existing| {
                existing == bytes.as_slice()
            })? {
                Placed::Written | Placed::Unchanged => self.counts.sync_keys += 1,
                Placed::Skipped => {}
            }
        }
        Ok(())
    }

    fn credentials(&mut self, stored: Vec<StoredCredential>) -> io::Result<()> {
        for assembled in credentials::assemble(&self.layout.credential_prefix, stored) {
            let (account, secret) = match assembled {
                Assembled::Secret { account, secret } => (account, secret),
                Assembled::Incomplete => {
                    self.counts.credentials_incomplete += 1;
                    continue;
                }
                Assembled::Invalid => {
                    self.counts.skipped_invalid += 1;
                    continue;
                }
                Assembled::Orphan => {
                    self.counts.credential_chunks_orphaned += 1;
                    continue;
                }
            };
            let purpose = names::secret_purpose(&account, self.layout.test_instance);
            let sealed = self.sealer.seal(&secret, &purpose)?;
            let sealer = self.sealer;
            let same = |existing: &[u8]| {
                sealer
                    .open(existing, &purpose)
                    .is_some_and(|plain| plain[..] == secret[..])
            };
            match self.place(
                &[names::SECRETS_FOLDER],
                &names::secret_file(&account),
                &sealed,
                &same,
            )? {
                Placed::Written | Placed::Unchanged => self.counts.credentials += 1,
                Placed::Skipped => {}
            }
        }
        Ok(())
    }

    pub(super) fn sweep(&mut self) -> io::Result<()> {
        let mut folders: Vec<Vec<&str>> = vec![vec![], vec![names::KEPT_FOLDER]];
        for base in [vec![], vec![names::KEPT_FOLDER]] {
            for sub in [
                vec![names::CONFIG_FOLDER],
                vec![names::CONFIG_FOLDER, names::THEMES_FOLDER],
                vec![names::SYNC_FOLDER],
                vec![names::SECRETS_FOLDER],
            ] {
                folders.push(base.iter().chain(sub.iter()).copied().collect());
            }
        }
        for parts in folders {
            if let Ok(Some(dir)) = self.webui.folder(&parts, false) {
                self.counts.partials_swept += dir.sweep_partials()? as u64;
            }
        }
        Ok(())
    }

    pub(super) fn steps(&mut self, stored: Vec<StoredCredential>) -> StepResult {
        self.sweep().map_err(|e| (Stage::Lock, e))?;
        self.documents().map_err(|e| (Stage::Documents, e))?;
        self.config().map_err(|e| (Stage::Config, e))?;
        self.sync_keys().map_err(|e| (Stage::SyncKeys, e))?;
        self.credentials(stored)
            .map_err(|e| (Stage::Credentials, e))
    }
}
