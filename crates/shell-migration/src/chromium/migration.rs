use super::*;

fn report_bytes(report: &ChromiumReport) -> io::Result<Vec<u8>> {
    serde_json::to_vec_pretty(&report.to_json()).map_err(io::Error::other)
}

pub fn migrate_chromium(layout: &Layout, sealer: &dyn Sealer, faults: &Faults) -> ChromiumReport {
    migrate_towards(Direction::ToWebui, layout, sealer, faults, true)
}

pub fn return_chromium(layout: &Layout, sealer: &dyn Sealer, faults: &Faults) -> ChromiumReport {
    migrate_towards(Direction::BackToApp, layout, sealer, faults, true)
}

pub fn return_chromium_again(
    layout: &Layout,
    sealer: &dyn Sealer,
    faults: &Faults,
) -> ChromiumReport {
    migrate_towards(Direction::BackToApp, layout, sealer, faults, false)
}

fn migrate_towards(
    direction: Direction,
    layout: &Layout,
    sealer: &dyn Sealer,
    faults: &Faults,
    new_try: bool,
) -> ChromiumReport {
    let started = Instant::now();
    let mut report = ChromiumReport {
        outcome: Outcome::Failed,
        failed_stage: None,
        counts: ChromiumCounts::default(),
        duration_ms: 0,
        attempt: 1,
        prior_failed_stage: None,
        run: fsafe::run_id(),
    };
    let finish = |mut report: ChromiumReport| {
        report.duration_ms = started.elapsed().as_millis().min(u64::MAX as u128) as u64;
        report
    };
    let refuse = |mut report: ChromiumReport, stage: ChromiumStage| {
        report.outcome = Outcome::Refused;
        report.failed_stage = Some(stage);
        finish(report)
    };

    if check_layout(layout).is_err() {
        return refuse(report, ChromiumStage::Layout);
    }
    let begun = direction == Direction::BackToApp
        && matches!(
            fsafe::entry(&layout.webui_data.join(direction.progress())),
            Ok(Entry::File)
        );
    if !begun && matches!(fsafe::entry(&layout.rnw_chromium), Ok(Entry::Missing)) {
        report.outcome = Outcome::NothingToMigrate;
        return finish(report);
    }
    let webui = match Root::open_or_create(&layout.webui_data) {
        Ok(webui) => webui,
        Err(error) if fsafe::is_unsafe(&error) => return refuse(report, ChromiumStage::Layout),
        Err(_) => {
            report.failed_stage = Some(ChromiumStage::Layout);
            return finish(report);
        }
    };
    let source = source_root(&layout.rnw_chromium);
    let unreadable = source.is_err();
    if unreadable && !begun {
        return refuse(report, ChromiumStage::Layout);
    }
    let rnw = source.unwrap_or_default();
    if rnw
        .as_ref()
        .is_some_and(|root| overlapping(&root.resolved, &webui.resolved))
    {
        return refuse(report, ChromiumStage::Layout);
    }

    let lock = match MigrationLock::take(&webui) {
        Locking::Held(lock) => lock,
        Locking::Unsafe => return refuse(report, ChromiumStage::Lock),
        Locking::Busy => {
            report.outcome = Outcome::Busy;
            report.failed_stage = Some(ChromiumStage::Lock);
            return finish(report);
        }
        Locking::Failed => {
            report.failed_stage = Some(ChromiumStage::Lock);
            return finish(report);
        }
    };

    if !matches!(
        webui.dir().entry(direction.marker()),
        Ok(Entry::Missing | Entry::File)
    ) {
        return refuse(report, ChromiumStage::Marker);
    }
    if read_report(&webui, direction.marker())
        .filter(valid_chromium_marker)
        .is_some()
    {
        report.outcome = Outcome::AlreadyMigrated;
        return finish(report);
    }
    let previous = match webui.dir().read(direction.attempt(), REPORT_LIMIT) {
        Ok(Fetched::Data(bytes)) => serde_json::from_slice::<Value>(&bytes)
            .ok()
            .filter(valid_chromium_attempt),
        _ => None,
    };
    report.attempt = previous
        .as_ref()
        .and_then(|previous| previous.get("attempt").and_then(Value::as_u64))
        .map_or(1, |previous| {
            previous.saturating_add(u64::from(new_try)).min(ATTEMPT_CAP)
        });
    report.prior_failed_stage = previous.as_ref().and_then(prior_failed_stage);

    let mut run = Run {
        direction,
        webui: &webui,
        sealer,
        faults,
        run: report.run.clone(),
        counts: ChromiumCounts::default(),
        commits: 0,
        kept: None,
        journal: Vec::new(),
        rollback_steps: 0,
    };
    let stepped = run.steps(rnw.as_ref());
    if let Err((_, error)) = &stepped {
        if crashed(error) {
            report.outcome = Outcome::Failed;
            report.counts = run.counts.clone();
            return finish(report);
        }
    }
    if let Err((ChromiumStage::Space | ChromiumStage::Staging, error)) = &stepped {
        if out_of_space(error) && run.counts.swap_rolled_back == 0 && run.counts.key_carried == 0 {
            run.clear_staging();
        }
    }
    report.counts = run.counts.clone();
    let write_attempt = |report: &mut ChromiumReport| {
        if report_bytes(report)
            .and_then(|bytes| webui.dir().write(direction.attempt(), &bytes))
            .is_err()
        {
            report.failed_stage = Some(ChromiumStage::Report);
        }
    };
    match stepped {
        Err((stage, _error)) => {
            report.outcome = Outcome::Failed;
            report.failed_stage = Some(stage);
            let mut report = finish(report);
            write_attempt(&mut report);
            return report;
        }
        Ok(Step::Busy) => {
            report.outcome = Outcome::Busy;
            report.failed_stage = Some(ChromiumStage::InUse);
            let mut report = finish(report);
            write_attempt(&mut report);
            return report;
        }
        Ok(Step::Nothing) if unreadable => return refuse(report, ChromiumStage::Layout),
        Ok(Step::Nothing) => report.outcome = Outcome::NothingToMigrate,
        Ok(Step::Done) => {
            report.outcome = if report.counts.skipped() > 0 {
                Outcome::MigratedWithSkips
            } else {
                Outcome::Migrated
            }
        }
    }
    let mut report = finish(report);
    let root = webui.dir();
    let commits = [
        (direction.attempt(), ChromiumStage::Report),
        (direction.marker(), ChromiumStage::Marker),
    ];
    for (name, stage) in commits {
        let written = report_bytes(&report).and_then(|bytes| run.write(root, name, &bytes));
        if written.is_err() {
            report.outcome = Outcome::Failed;
            report.failed_stage = Some(stage);
            write_attempt(&mut report);
            return report;
        }
    }
    let _ = root.remove_file(direction.progress());
    drop(lock);
    report
}
