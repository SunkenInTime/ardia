use super::*;

pub(super) fn files(
    files: &IndexMap<String, FileMeta>,
    now: Millis,
    prune_grace: Millis,
) -> Vec<String> {
    let snapshots = files.values().filter(|file| file.k == FileKind::Snapshot);
    let snapshots: Vec<_> = snapshots.filter_map(|file| file.vv.as_ref()).collect();
    let covers_more = |vv: &BTreeMap<String, u64>, file: &FileMeta| match (&file.k, &file.vv) {
        (FileKind::Log, _) => covered(vv, (&file.d, file.s.unwrap_or(u64::MAX))),
        (FileKind::Snapshot, Some(own)) => dominates(vv, own) && !dominates(own, vv),
        _ => false,
    };
    files
        .iter()
        .filter(|(_, file)| now.saturating_sub(file.at) >= prune_grace)
        .filter(|(_, file)| snapshots.iter().any(|vv| covers_more(vv, file)))
        .map(|(id, _)| id.clone())
        .collect()
}
