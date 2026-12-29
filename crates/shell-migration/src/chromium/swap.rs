use super::*;

impl Run<'_> {
    fn back_up_live(&mut self, targets: &[String], webui: &WebUIState) -> StepResult<()> {
        let backup = |e| (ChromiumStage::Backup, e);
        let Some(chromium) = self.chromium(false).map_err(backup)? else {
            return Ok(());
        };
        let mut left = Vec::new();
        for name in chromium.list().map_err(backup)? {
            let replaced = targets.iter().any(|to| to.eq_ignore_ascii_case(&name));
            if !replaced
                && chromium.entry(&name).map_err(backup)? == Entry::Directory
                && has_preferences(&chromium, &name).map_err(backup)?
            {
                left.push(name);
            }
        }
        if left.is_empty() && !webui.exists() {
            return Ok(());
        }
        if webui.exists() {
            let len = match chromium.open_source(names::LOCAL_STATE).map_err(backup)? {
                Opened::File(_, meta) => meta.len(),
                _ => return Err(backup(fsafe::unsafe_path(names::LOCAL_STATE.into()))),
            };
            self.room_for_bytes(len)
                .map_err(|e| (ChromiumStage::Space, e))?;
            self.keep_local_state(&chromium).map_err(backup)?;
        }
        let chromium = Arc::new(chromium);
        let kept = Arc::new(self.kept().map_err(backup)?.try_clone().map_err(backup)?);
        let mut jobs = Vec::new();
        for name in &left {
            let inner = chromium
                .child(name, false)
                .and_then(|inner| inner.ok_or_else(|| fsafe::unsafe_path(name.clone().into())))
                .map_err(backup)?;
            let made = kept
                .child(name, true)
                .and_then(|made| made.ok_or_else(|| fsafe::unsafe_path(name.clone().into())))
                .map_err(backup)?;
            self.scan(Arc::new(inner), Arc::new(made), &mut Vec::new(), &mut jobs)
                .map_err(backup)?;
        }
        self.room_for(&jobs)
            .map_err(|e| (ChromiumStage::Space, e))?;
        let files = self.copy(&jobs);
        drop(jobs);
        files.map_err(backup)?;
        self.counts.webui_profiles_backed_up += left.len() as u64;
        Ok(())
    }

    fn keep_local_state(&mut self, chromium: &Dir) -> io::Result<()> {
        let kept = self.kept()?;
        if kept.entry(names::LOCAL_STATE)? != Entry::Missing {
            return Ok(());
        }
        let (mut live, meta) = match chromium.open_source(names::LOCAL_STATE)? {
            Opened::File(file, meta) => (file, meta),
            Opened::Missing => return Ok(()),
            _ => return Err(fsafe::unsafe_path(names::LOCAL_STATE.into())),
        };
        let mut buffer = vec![0u8; COPY_BUFFER];
        let (staged, _) = kept.stage_copy(&mut live, &mut buffer, modified(&meta))?;
        kept.commit(staged, names::LOCAL_STATE)?;
        self.counts.local_state_kept = 1;
        Ok(())
    }

    fn move_aside(&mut self, to: &str) -> io::Result<bool> {
        let chromium = self.live()?;
        if chromium.entry(to)? == Entry::Missing {
            return Ok(false);
        }
        self.keep_local_state(&chromium)?;
        self.checkpoint()?;
        let kept = self.kept()?;
        moved(|| chromium.move_to(to, kept, to))?;
        self.counts.profiles_replaced += 1;
        Ok(true)
    }

    fn install(&mut self, to: &str) -> io::Result<()> {
        let staging = self.staging(false)?;
        let staged = match &staging {
            Some(staging) => staging.entry(to)? == Entry::Directory,
            None => false,
        };
        let chromium = self.live()?;
        let present = chromium.entry(to)?;
        let Some(staging) = staging.filter(|_| staged) else {
            return if present == Entry::Directory {
                Ok(())
            } else {
                Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    "a staged profile went missing",
                ))
            };
        };
        if self.move_aside(to)? {
            self.journal.push(Undo::MovedAside(to.to_string()));
        }
        self.checkpoint()?;
        moved(|| staging.move_to(to, &chromium, to))?;
        self.journal.push(Undo::Installed(to.to_string()));
        Ok(())
    }

    fn write_key(&mut self, encrypted_key: &str, webui: &WebUIState) -> io::Result<()> {
        let chromium = self.live()?;
        let existing = match webui {
            WebUIState::Parsed(state) => Some(state),
            _ => None,
        };
        let bytes = merged_local_state(existing, encrypted_key);
        self.write(&chromium, names::LOCAL_STATE, &bytes)?;
        self.journal.push(Undo::LocalState {
            previous: webui.exists(),
        });
        self.counts.key_carried = 1;
        Ok(())
    }

    pub(super) fn replaces_present(&self, mode: Mode) -> bool {
        mode == Mode::Replace || self.direction == Direction::BackToApp
    }

    fn reconcile(&self, progress: &mut Progress, webui: &WebUIState) -> io::Result<()> {
        let staging = self.staging(false)?;
        let live = self.chromium(false)?;
        let mut undone = Vec::new();
        for to in &progress.installed {
            let in_staging = match &staging {
                Some(staging) => staging.entry(to)? == Entry::Directory,
                None => false,
            };
            let in_live = match &live {
                Some(live) => live.entry(to)? == Entry::Directory,
                None => false,
            };
            if in_staging && !in_live {
                undone.push(to.clone());
            }
        }
        for to in undone {
            progress.installed.remove(&to);
        }
        let wanted = progress
            .key
            .as_deref()
            .filter(|_| progress.mode == Mode::Replace);
        if progress.local_state && wanted.is_some() && webui.encrypted_key() != wanted {
            progress.local_state = false;
        }
        Ok(())
    }

    pub(super) fn swap(&mut self, progress: &mut Progress, webui: &WebUIState) -> StepResult<()> {
        let swap = |e| (ChromiumStage::Swap, e);
        self.reconcile(progress, webui).map_err(swap)?;
        let targets: Vec<String> = progress.profiles.iter().map(|(_, to)| to.clone()).collect();
        let pending: Vec<String> = targets
            .iter()
            .filter(|to| !progress.installed.contains(*to))
            .cloned()
            .collect();
        if !progress.local_state {
            let key = progress.key.clone().filter(|key| {
                progress.mode == Mode::Replace && webui.encrypted_key() != Some(key.as_str())
            });
            if let Some(key) = key {
                self.back_up_live(&pending, webui)?;
                for to in &pending {
                    if self.move_aside(to).map_err(swap)? {
                        self.journal.push(Undo::MovedAside(to.clone()));
                    }
                }
                self.write_key(&key, webui)
                    .map_err(|e| (ChromiumStage::LocalState, e))?;
            }
            progress.local_state = true;
            self.save_progress(progress)?;
        }
        for to in &pending {
            if !self.replaces_present(progress.mode)
                && self.live().and_then(|live| live.entry(to)).map_err(swap)? == Entry::Directory
            {
                continue;
            }
            self.install(to).map_err(swap)?;
            progress.installed.insert(to.clone());
            self.save_progress(progress)?;
        }
        Ok(())
    }

    fn rollback_step(&mut self) -> io::Result<()> {
        self.rollback_steps += 1;
        if self.faults.crash_in_rollback_at == Some(self.rollback_steps) {
            return Err(io::Error::other(Crash));
        }
        Ok(())
    }

    pub(super) fn roll_back(&mut self, progress: &mut Progress) -> io::Result<()> {
        let journal = std::mem::take(&mut self.journal);
        for undo in journal.into_iter().rev() {
            let chromium = self.live()?;
            match undo {
                Undo::Installed(name) => {
                    let staging = self.staging(true)?.ok_or_else(|| {
                        fsafe::unsafe_path(self.direction.staging_folder().into())
                    })?;
                    progress.installed.remove(&name);
                    self.rollback_step()?;
                    self.save_progress_now(progress)?;
                    self.rollback_step()?;
                    moved(|| chromium.move_to(&name, &staging, &name))?;
                }
                Undo::LocalState { previous } => {
                    progress.installed.clear();
                    progress.local_state = false;
                    self.rollback_step()?;
                    self.save_progress_now(progress)?;
                    self.rollback_step()?;
                    if previous {
                        let kept = self.kept()?;
                        let mut saved = match kept.open_source(names::LOCAL_STATE)? {
                            Opened::File(file, _) => file,
                            _ => return Err(io::Error::other("the kept Local State is gone")),
                        };
                        let staged = chromium.stage_from(&mut saved)?;
                        chromium.commit(staged, names::LOCAL_STATE)?;
                    } else {
                        chromium.remove_file(names::LOCAL_STATE)?;
                    }
                }
                Undo::MovedAside(name) => {
                    if chromium.entry(&name)? == Entry::Missing {
                        self.rollback_step()?;
                        let kept = self.kept()?;
                        moved(|| kept.move_to(&name, &chromium, &name))?;
                    }
                }
            }
        }
        self.counts.swap_rolled_back = u64::from(self.rollback_steps > 0);
        Ok(())
    }

    pub(super) fn put_back(&mut self, progress: &mut Progress) -> io::Result<()> {
        let staging = self
            .staging(true)?
            .ok_or_else(|| fsafe::unsafe_path(self.direction.staging_folder().into()))?;
        let live = self.live()?;
        for (_, to) in &progress.profiles {
            if staging.entry(to)? == Entry::Missing && live.entry(to)? == Entry::Directory {
                self.rollback_step()?;
                moved(|| live.move_to(to, &staging, to))?;
            }
        }
        let mut aside = Vec::new();
        for name in &progress.kept {
            aside.extend(
                self.webui
                    .folder(&[self.direction.kept_folder(), name], false)?,
            );
        }
        let wrote_key = progress.mode == Mode::Replace
            && progress.key.is_some()
            && webui_state(Some(&live))?.encrypted_key() == progress.key.as_deref();
        if wrote_key {
            self.rollback_step()?;
            let mut before = None;
            for folder in &aside {
                let theirs = webui_state(Some(folder))?.encrypted_key() == progress.key.as_deref();
                if before.is_none() && !theirs {
                    if let Opened::File(file, _) = folder.open_source(names::LOCAL_STATE)? {
                        before = Some(file);
                    }
                }
            }
            match before {
                Some(mut before) => {
                    let staged = live.stage_from(&mut before)?;
                    live.commit(staged, names::LOCAL_STATE)?;
                }
                None => live.remove_file(names::LOCAL_STATE)?,
            }
        }
        for (_, to) in &progress.profiles {
            for folder in &aside {
                if folder.entry(to)? == Entry::Directory {
                    self.rollback_step()?;
                    if live.entry(to)? != Entry::Missing {
                        let kept = self.kept()?;
                        moved(|| live.move_to(to, kept, to))?;
                    }
                    moved(|| folder.move_to(to, &live, to))?;
                    break;
                }
            }
        }
        self.rollback_step()?;
        progress.installed.clear();
        progress.local_state = false;
        progress.kept.clear();
        self.save_progress_now(progress)?;
        self.counts.swap_rolled_back = 1;
        Ok(())
    }
}
