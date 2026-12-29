use super::*;

impl Run<'_> {
    fn staged_whole(&self) -> io::Result<Option<Progress>> {
        let Some(mut progress) = self.read_progress()?.filter(|progress| progress.staged) else {
            return Ok(None);
        };
        let (staging, live) = (self.staging(false)?, self.chromium(false)?);
        let holds = |dir: &Option<Dir>, name: &str| match dir {
            Some(dir) => dir.entry(name).map(|entry| entry == Entry::Directory),
            None => Ok(false),
        };
        let mut installed = BTreeSet::new();
        for (_, to) in &progress.profiles {
            if holds(&staging, to)? {
                continue;
            }
            if !holds(&live, to)? || (staging.is_none() && !progress.installed.contains(to)) {
                return Ok(None);
            }
            installed.insert(to.clone());
        }
        progress.installed = installed;
        Ok(Some(progress))
    }

    fn finish_staged(&mut self) -> StepResult<Option<Step>> {
        let Some(mut progress) = self
            .staged_whole()
            .map_err(|e| (ChromiumStage::Progress, e))?
        else {
            return Ok(None);
        };
        let in_use = |e| (ChromiumStage::InUse, e);
        let live = self.live().map_err(|e| (ChromiumStage::Layout, e))?;
        if live.held_open(names::CHROMIUM_LOCK_FILE).map_err(in_use)? {
            return Ok(Some(Step::Busy));
        }
        let _lock = live
            .hold_lockfile(names::CHROMIUM_LOCK_FILE)
            .map_err(in_use)?;
        let webui = webui_state(Some(&live)).map_err(|e| (ChromiumStage::LocalState, e))?;
        [
            self.counts.skipped_links,
            self.counts.skipped_invalid,
            self.counts.skipped_clash,
        ] = progress.skipped;
        [self.counts.key_missing, self.counts.key_unreadable] = progress.key_lost;
        if progress.installed.len() < progress.profiles.len() {
            progress.kept.push(self.kept_name());
            if let Err((stage, error)) = self.save_progress(&progress) {
                let undone = match crashed(&error) {
                    true => Ok(()),
                    false => self.put_back(&mut progress),
                };
                return Err((stage, undone.err().filter(crashed).unwrap_or(error)));
            }
        }
        self.finish(progress, &webui).map(Some)
    }

    pub(super) fn steps(&mut self, rnw: Option<&Root>) -> StepResult<Step> {
        self.sweep().map_err(|e| (ChromiumStage::Lock, e))?;
        if self.direction == Direction::BackToApp {
            if let Some(step) = self.finish_staged()? {
                return Ok(step);
            }
        }
        let Some(rnw) = rnw else {
            return Ok(Step::Nothing);
        };
        let source = rnw.dir();
        let in_use = |e| (ChromiumStage::InUse, e);
        if source
            .held_open(names::CHROMIUM_LOCK_FILE)
            .map_err(in_use)?
        {
            return Ok(Step::Busy);
        }
        let chromium = self
            .chromium(false)
            .map_err(|e| (ChromiumStage::Layout, e))?;
        if let Some(chromium) = &chromium {
            if chromium
                .held_open(names::CHROMIUM_LOCK_FILE)
                .map_err(in_use)?
            {
                return Ok(Step::Busy);
            }
        }
        let stored = self
            .read_progress()
            .map_err(|e| (ChromiumStage::Progress, e))?
            .filter(|progress| progress.staged && self.direction == Direction::ToWebui);
        let stored_was_some = stored.is_some();
        let planned = match &stored {
            Some(progress) if !progress.profiles.is_empty() => progress.profiles.clone(),
            _ => self.plan(source).map_err(|e| (ChromiumStage::Scan, e))?,
        };
        if planned.is_empty() {
            return Ok(Step::Nothing);
        }
        let _rnw_lock = source
            .hold_lockfile(names::CHROMIUM_LOCK_FILE)
            .map_err(in_use)?;
        let _webui_lock = self
            .live()
            .and_then(|live| live.hold_lockfile(names::CHROMIUM_LOCK_FILE))
            .map_err(in_use)?;
        let chromium = self
            .chromium(false)
            .map_err(|e| (ChromiumStage::Layout, e))?;

        let local = |e| (ChromiumStage::LocalState, e);
        let rnw_key = rnw_key(source, self.sealer).map_err(local)?;
        let webui = webui_state(chromium.as_ref()).map_err(local)?;
        match rnw_key {
            RnwKey::Missing => self.counts.key_missing = 1,
            RnwKey::Unreadable => self.counts.key_unreadable = 1,
            RnwKey::Ready(_) => {}
        }
        if matches!(webui, WebUIState::Malformed | WebUIState::Oversized) {
            self.counts.local_state_malformed = 1;
        }

        let usable = stored.filter(|progress| {
            progress.mode == Mode::Replace
                || (webui.encrypted_key() == progress.key.as_deref()
                    && progress.key.as_deref() == rnw_key.encrypted_key())
        });
        let planned = match (&usable, stored_was_some) {
            (None, true) => self.plan(source).map_err(|e| (ChromiumStage::Scan, e))?,
            _ => planned,
        };
        if planned.is_empty() && usable.is_none() {
            return Ok(Step::Nothing);
        }
        let stored = usable;
        let progress = match stored {
            Some(mut progress) => {
                let current = rnw_key.encrypted_key().map(str::to_string);
                self.restage(source, &mut progress, current)?;
                progress
            }
            None => {
                let shared = rnw_key.encrypted_key().is_some()
                    && rnw_key.encrypted_key() == webui.encrypted_key();
                let mode = if shared {
                    Mode::Restored
                } else {
                    Mode::Replace
                };
                let mut profiles = Vec::new();
                for (from, to) in planned {
                    let present = match &chromium {
                        Some(chromium) => {
                            chromium.entry(&to).map_err(|e| (ChromiumStage::Scan, e))?
                                == Entry::Directory
                        }
                        None => false,
                    };
                    if !self.replaces_present(mode) && present {
                        continue;
                    }
                    profiles.push((from, to));
                }
                let progress = Progress {
                    mode,
                    key: rnw_key.encrypted_key().map(str::to_string),
                    skipped: [0; 3],
                    profiles,
                    staged: false,
                    local_state: false,
                    installed: BTreeSet::new(),
                    kept: match self.direction {
                        Direction::ToWebui => Vec::new(),
                        Direction::BackToApp => vec![self.kept_name()],
                    },
                    key_lost: [self.counts.key_missing, self.counts.key_unreadable],
                };
                if !progress.profiles.is_empty() {
                    self.stage_profiles(source, &progress.profiles)?;
                }
                let progress = Progress {
                    staged: true,
                    skipped: [
                        self.counts.skipped_links,
                        self.counts.skipped_invalid,
                        self.counts.skipped_clash,
                    ],
                    ..progress
                };
                self.save_progress(&progress)?;
                progress
            }
        };
        self.finish(progress, &webui)
    }

    fn finish(&mut self, mut progress: Progress, webui: &WebUIState) -> StepResult<Step> {
        self.counts.key_shared = u64::from(progress.mode == Mode::Restored);

        let started_here = !progress.local_state;
        if let Err((stage, error)) = self.swap(&mut progress, webui) {
            if crashed(&error) {
                return Err((stage, error));
            }
            let undone = match self.direction {
                Direction::BackToApp => self.put_back(&mut progress),
                Direction::ToWebui if started_here => self.roll_back(&mut progress),
                Direction::ToWebui => Ok(()),
            };
            return Err((stage, undone.err().filter(crashed).unwrap_or(error)));
        }
        self.counts.profiles = progress.installed.len() as u64;
        let targets: Vec<String> = progress.profiles.iter().map(|(_, to)| to.clone()).collect();
        if let Some(chromium) = self.chromium(false).map_err(|e| (ChromiumStage::Swap, e))? {
            for name in chromium.list().map_err(|e| (ChromiumStage::Swap, e))? {
                if names::webui_profile_name(&name)
                    && !targets.iter().any(|to| to.eq_ignore_ascii_case(&name))
                    && chromium
                        .entry(&name)
                        .map_err(|e| (ChromiumStage::Swap, e))?
                        == Entry::Directory
                {
                    self.counts.webui_profiles_left += 1;
                }
            }
        }
        let _ = self
            .webui
            .dir()
            .remove_tree(self.direction.staging_folder());
        Ok(Step::Done)
    }

    fn restage(
        &mut self,
        source: &Dir,
        progress: &mut Progress,
        current: Option<String>,
    ) -> StepResult<()> {
        let scan = |e| (ChromiumStage::Scan, e);
        let live = self.chromium(false).map_err(scan)?;
        if progress.key != current {
            progress.key = current;
            progress.mode = Mode::Replace;
            progress.local_state = false;
            progress.installed.clear();
        }
        let mut planned = std::mem::take(&mut progress.profiles);
        for (from, to) in self.plan(source).map_err(scan)? {
            if !planned
                .iter()
                .any(|(_, known)| known.eq_ignore_ascii_case(&to))
            {
                planned.push((from, to));
            }
        }
        let mut profiles = Vec::new();
        let mut pending = Vec::new();
        for (from, to) in planned {
            let in_live = match &live {
                Some(live) => live.entry(&to).map_err(scan)? == Entry::Directory,
                None => false,
            };
            if progress.installed.contains(&to) && in_live {
                profiles.push((from, to));
                continue;
            }
            progress.installed.remove(&to);
            if progress.mode == Mode::Restored && in_live {
                profiles.push((from, to));
                continue;
            }
            if source.entry(&from).map_err(scan)? == Entry::Directory {
                pending.push((from.clone(), to.clone()));
                profiles.push((from, to));
            }
        }
        profiles.sort_by(|a, b| a.1.cmp(&b.1));
        progress.profiles = profiles;
        if !pending.is_empty() {
            self.stage_profiles(source, &pending)?;
        }
        progress.skipped = [
            self.counts.skipped_links,
            self.counts.skipped_invalid,
            self.counts.skipped_clash,
        ];
        self.save_progress(progress)
    }

    pub(super) fn clear_staging(&mut self) {
        let live = self
            .chromium(false)
            .ok()
            .flatten()
            .and_then(|chromium| webui_state(Some(&chromium)).ok());
        let live_key = live.as_ref().and_then(WebUIState::encrypted_key);
        let committed = matches!(self.read_progress(), Ok(Some(progress)) if progress.local_state
            || (progress.mode == Mode::Replace && progress.key.is_some() && progress.key.as_deref() == live_key));
        let _ = self
            .webui
            .dir()
            .remove_tree(self.direction.staging_folder());
        if !committed {
            let _ = self.webui.dir().remove_file(self.direction.progress());
        }
        self.counts.staging_cleared = 1;
    }
}
