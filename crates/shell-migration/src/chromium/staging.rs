use super::*;

impl Run<'_> {
    pub(super) fn checkpoint(&mut self) -> io::Result<()> {
        self.commits += 1;
        if self.faults.crash_at_commit == Some(self.commits) {
            return Err(io::Error::other(Crash));
        }
        if self.faults.fail_at_commit == Some(self.commits) {
            return Err(io::Error::other("stopped before a rename"));
        }
        Ok(())
    }

    pub(super) fn write(&mut self, dir: &Dir, name: &str, bytes: &[u8]) -> io::Result<()> {
        let staged = dir.stage(bytes)?;
        if let Err(error) = self.checkpoint() {
            if crashed(&error) {
                dir.abandon(staged);
            } else {
                dir.discard(staged);
            }
            return Err(error);
        }
        dir.commit(staged, name)
    }

    fn progress_bytes(progress: &Progress) -> io::Result<Vec<u8>> {
        serde_json::to_vec_pretty(&progress.to_json()).map_err(io::Error::other)
    }

    pub(super) fn save_progress(&mut self, progress: &Progress) -> StepResult<()> {
        let bytes = Self::progress_bytes(progress).map_err(|e| (ChromiumStage::Progress, e))?;
        let root = self.webui.dir();
        self.write(root, self.direction.progress(), &bytes)
            .map_err(|e| (ChromiumStage::Progress, e))
    }

    pub(super) fn save_progress_now(&self, progress: &Progress) -> io::Result<()> {
        self.webui
            .dir()
            .write(self.direction.progress(), &Self::progress_bytes(progress)?)
    }

    pub(super) fn read_progress(&self) -> io::Result<Option<Progress>> {
        let Fetched::Data(bytes) = self
            .webui
            .dir()
            .read(self.direction.progress(), PROGRESS_LIMIT)?
        else {
            return Ok(None);
        };
        let value: Value = serde_json::from_slice(&bytes).unwrap_or_default();
        let mut progress = Progress::parse(&value, self.direction);
        if let Some(progress) = &mut progress {
            if self.direction == Direction::BackToApp && value.get("kept").is_none() {
                progress.kept = self.unlisted_kept()?;
            }
        }
        Ok(progress)
    }

    fn unlisted_kept(&self) -> io::Result<Vec<String>> {
        let folder = self.direction.kept_folder();
        let Some(kept) = self.webui.folder(&[folder], false)? else {
            return Ok(Vec::new());
        };
        let mut names = Vec::new();
        for name in kept.list()? {
            if kept.entry(&name)? == Entry::Directory {
                let changed =
                    std::fs::symlink_metadata(self.webui.resolved.join(folder).join(&name))?
                        .modified()?;
                names.push((changed, name));
            }
        }
        names.sort();
        Ok(names.into_iter().map(|(_, name)| name).collect())
    }

    pub(super) fn kept_name(&self) -> String {
        format!("{}-{}", self.direction.target_folder(), self.run)
    }

    pub(super) fn kept(&mut self) -> io::Result<&Dir> {
        if self.kept.is_none() {
            let folder = self.kept_name();
            let root = self
                .webui
                .folder(&[self.direction.kept_folder()], true)?
                .ok_or_else(|| fsafe::unsafe_path(self.direction.kept_folder().into()))?;
            if root.entry(&folder)? != Entry::Missing {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "a backup folder is never written twice",
                ));
            }
            let kept = root
                .child(&folder, true)?
                .ok_or_else(|| fsafe::unsafe_path(folder.into()))?;
            self.kept = Some(kept);
        }
        Ok(self.kept.as_ref().expect("kept folder was just made"))
    }

    pub(super) fn chromium(&self, create: bool) -> io::Result<Option<Dir>> {
        self.webui.folder(&[self.direction.target_folder()], create)
    }

    pub(super) fn live(&self) -> io::Result<Dir> {
        self.chromium(true)?
            .ok_or_else(|| fsafe::unsafe_path(self.direction.target_folder().into()))
    }

    pub(super) fn staging(&self, create: bool) -> io::Result<Option<Dir>> {
        self.webui
            .folder(&[self.direction.staging_folder()], create)
    }

    pub(super) fn sweep(&mut self) -> io::Result<()> {
        self.counts.partials_swept += self.webui.dir().sweep_partials()? as u64;
        if let Some(chromium) = self.chromium(false)? {
            self.counts.partials_swept += chromium.sweep_partials()? as u64;
        }
        Ok(())
    }

    pub(super) fn plan(&mut self, source: &Dir) -> io::Result<Vec<(String, String)>> {
        let mut planned = BTreeMap::new();
        let mut names_in_source = source.list()?;
        names_in_source.sort_by_key(|name| name != self.direction.default_profile());
        for name in names_in_source {
            let Some(target) = self.direction.profile_folder(&name) else {
                continue;
            };
            match source.entry(&name)? {
                Entry::Directory => {}
                Entry::Link => {
                    self.counts.skipped_links += 1;
                    continue;
                }
                Entry::Missing => continue,
                Entry::File | Entry::Other => {
                    self.counts.skipped_invalid += 1;
                    continue;
                }
            }
            if planned.contains_key(&names::folded(&target)) {
                self.counts.skipped_clash += 1;
                continue;
            }
            planned.insert(names::folded(&target), (name, target));
        }
        let mut profiles: Vec<(String, String)> = planned.into_values().collect();
        profiles.sort_by(|a, b| a.1.cmp(&b.1));
        Ok(profiles)
    }

    pub(super) fn scan(
        &mut self,
        source: Arc<Dir>,
        target: Arc<Dir>,
        parents: &mut Vec<String>,
        jobs: &mut Vec<Job>,
    ) -> io::Result<()> {
        let mut wanted = BTreeSet::new();
        for name in source.list()? {
            if names::profile_transient(parents, &name) {
                continue;
            }
            match source.entry(&name)? {
                Entry::Missing => {}
                Entry::Link => self.counts.skipped_links += 1,
                Entry::Other => self.counts.skipped_invalid += 1,
                Entry::Directory if parents.len() + 1 >= DEPTH_LIMIT => {
                    self.counts.skipped_invalid += 1
                }
                Entry::Directory => {
                    let Some(inner) = source.child(&name, false)? else {
                        continue;
                    };
                    if !matches!(target.entry(&name)?, Entry::Missing | Entry::Directory) {
                        target.remove_tree(&name)?;
                    }
                    let made = target
                        .child(&name, true)?
                        .ok_or_else(|| fsafe::unsafe_path(name.clone().into()))?;
                    wanted.insert(name.clone());
                    parents.push(name);
                    let scanned = self.scan(Arc::new(inner), Arc::new(made), parents, jobs);
                    parents.pop();
                    scanned?;
                }
                Entry::File => {
                    let meta = match opened_source(&source, &name)? {
                        Opened::File(_, meta) => meta,
                        Opened::Missing => continue,
                        Opened::Link => {
                            self.counts.skipped_links += 1;
                            continue;
                        }
                        Opened::NotRegular | Opened::HardLinked => {
                            self.counts.skipped_invalid += 1;
                            continue;
                        }
                    };
                    wanted.insert(name.clone());
                    if !matches!(target.entry(&name)?, Entry::Missing | Entry::File) {
                        target.remove_tree(&name)?;
                    }
                    jobs.push(Job {
                        from: Arc::clone(&source),
                        to: Arc::clone(&target),
                        name,
                        len: meta.len(),
                    });
                }
            }
        }
        for stale in target.list()? {
            if !wanted.contains(&stale) {
                target.remove_tree(&stale)?;
            }
        }
        Ok(())
    }

    pub(super) fn copy(&mut self, jobs: &[Job]) -> io::Result<u64> {
        let workers = if self.faults.fail_at_file.is_some() {
            1
        } else {
            COPY_WORKERS
        };
        let next = AtomicUsize::new(0);
        let done = AtomicUsize::new(0);
        let stop = AtomicBool::new(false);
        let bytes = AtomicU64::new(0);
        let tallies: [AtomicU64; 3] = Default::default();
        let failure: Mutex<Option<io::Error>> = Mutex::new(None);
        let fail_at_file = self.faults.fail_at_file;
        let fail = |error: io::Error| {
            stop.store(true, Ordering::SeqCst);
            failure
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get_or_insert(error);
        };
        std::thread::scope(|scope| {
            for _ in 0..workers.min(jobs.len().max(1)) {
                scope.spawn(|| {
                    let mut buffer = vec![0u8; COPY_BUFFER];
                    while !stop.load(Ordering::SeqCst) {
                        let index = next.fetch_add(1, Ordering::SeqCst);
                        let Some(job) = jobs.get(index) else {
                            break;
                        };
                        if fail_at_file.is_some_and(|limit| done.load(Ordering::SeqCst) >= limit) {
                            fail(io::Error::other("stopped before a file"));
                            break;
                        }
                        match copy_one(job, &mut buffer) {
                            Ok(Copied::Bytes(copied)) => {
                                bytes.fetch_add(copied, Ordering::SeqCst);
                                tallies[0].fetch_add(1, Ordering::SeqCst);
                            }
                            Ok(Copied::Vanished) => {}
                            Ok(Copied::Link) => {
                                tallies[1].fetch_add(1, Ordering::SeqCst);
                            }
                            Ok(Copied::Invalid) => {
                                tallies[2].fetch_add(1, Ordering::SeqCst);
                            }
                            Err(error) => fail(error),
                        }
                        done.fetch_add(1, Ordering::SeqCst);
                    }
                });
            }
        });
        self.counts.skipped_links += tallies[1].load(Ordering::SeqCst);
        self.counts.skipped_invalid += tallies[2].load(Ordering::SeqCst);
        match failure.into_inner().unwrap_or_else(|e| e.into_inner()) {
            Some(error) => Err(error),
            None => {
                self.counts.megabytes += bytes.load(Ordering::SeqCst).div_ceil(MEBIBYTE);
                Ok(tallies[0].load(Ordering::SeqCst))
            }
        }
    }

    pub(super) fn room_for(&self, jobs: &[Job]) -> io::Result<()> {
        self.room_for_bytes(jobs.iter().map(|job| job.len).sum())
    }

    pub(super) fn room_for_bytes(&self, needed: u64) -> io::Result<()> {
        let free = match self.faults.free_space {
            Some(free) => free,
            None => fsafe::free_space(&self.webui.resolved)?,
        };
        if free < needed.saturating_add(SPACE_MARGIN) {
            return Err(io::Error::new(
                io::ErrorKind::StorageFull,
                "not enough free space to copy the profiles",
            ));
        }
        Ok(())
    }

    pub(super) fn stage_profiles(
        &mut self,
        source: &Dir,
        profiles: &[(String, String)],
    ) -> StepResult<()> {
        let mut jobs = Vec::new();
        {
            let staging = self
                .staging(true)
                .and_then(|staging| {
                    staging
                        .ok_or_else(|| fsafe::unsafe_path(self.direction.staging_folder().into()))
                })
                .map_err(|e| (ChromiumStage::Scan, e))?;
            let targets: BTreeSet<&str> = profiles.iter().map(|(_, to)| to.as_str()).collect();
            for stale in staging.list().map_err(|e| (ChromiumStage::Scan, e))? {
                if !targets.contains(stale.as_str()) {
                    staging
                        .remove_tree(&stale)
                        .map_err(|e| (ChromiumStage::Scan, e))?;
                }
            }
            for (from, to) in profiles {
                let scanned = (|| -> io::Result<()> {
                    let inner = source.child(from, false)?.ok_or_else(|| {
                        io::Error::new(io::ErrorKind::NotFound, "the profile folder went away")
                    })?;
                    let made = staging
                        .child(to, true)?
                        .ok_or_else(|| fsafe::unsafe_path(to.into()))?;
                    self.scan(Arc::new(inner), Arc::new(made), &mut Vec::new(), &mut jobs)
                })();
                scanned.map_err(|e| (ChromiumStage::Scan, e))?;
            }
        }
        self.room_for(&jobs)
            .map_err(|e| (ChromiumStage::Space, e))?;
        let copied = self.copy(&jobs);
        drop(jobs);
        self.counts.files += copied.map_err(|e| (ChromiumStage::Staging, e))?;
        Ok(())
    }
}
