use super::*;

const NAME: &str = "report.pdf";
const NEXT: &str = "report (1).pdf";

fn row(id: &str, name: &str, from_ms: i64, to_ms: i64) -> DownloadRecord {
    DownloadRecord {
        id: id.to_owned(),
        source_url: String::new(),
        file_name: name.to_owned(),
        mime_type: None,
        expected_bytes: None,
        received_bytes: 1,
        state: DownloadState::Finished,
        failure: None,
        started_ms: from_ms,
        finished_ms: Some(to_ms),
    }
}

fn file(name: &str, made_ms: i64) -> StoredFile {
    let name = name.to_owned();
    StoredFile { name, made_ms }
}

#[test]
fn a_deleted_downloads_row_does_not_open_a_newer_file_with_its_name() {
    let old = row("old", NAME, 100_000, 110_000);
    let new = row("new", NAME, 500_000, 510_000);
    let listed = [new.clone(), old.clone()];
    let mut files = vec![file(NAME, 501_000)];
    assert_eq!(saved_file(&old, &listed, &files), None);
    assert_eq!(saved_file(&new, &listed, &files), Some(0));
    files.extend([file(NEXT, 900_000), file("report  (2).pdf", 101_000)]);
    assert_eq!(saved_file(&old, &listed, &files), Some(2), "its own file");
    files.push(file(NEXT, 102_000));
    assert_eq!(saved_file(&old, &listed, &files), None, "two could be");
}

#[test]
fn a_file_made_right_after_an_older_download_belongs_to_the_newer_one() {
    let old = row("z", NAME, 100_000, 110_000);
    for (started, made) in [(110_100, 110_300), (110_900, 110_000), (110_000, 110_000)] {
        let new = row("a", NAME, started, 115_000);
        let listed = [new.clone(), old.clone()];
        let files = [file(NAME, made)];
        assert_eq!(saved_file(&old, &listed, &files), None, "{started}");
        assert_eq!(saved_file(&new, &listed, &files), Some(0), "{started}");
    }
}

#[test]
fn a_file_whose_time_changed_still_opens() {
    let old = row("old", NAME, 100_000, 110_000);
    let next = row("next", NEXT, 104_000, 106_000);
    let files = [file(NEXT, 105_000), file(NAME, 9_000_000)];
    for listed in [vec![], vec![old.clone()], vec![next.clone(), old.clone()]] {
        assert_eq!(saved_file(&old, &listed, &files), Some(1));
    }
    let gone = saved_file(&old, &[next, old.clone()], &files[..1]);
    assert_eq!(gone, None, "the other download's file");
    let failed = DownloadRecord {
        state: DownloadState::Failed,
        ..row("new", NAME, 500_000, 510_000)
    };
    assert_eq!(saved_file(&old, &[failed], &[file(NAME, 501_000)]), Some(0));
}

#[test]
fn a_similar_file_that_another_row_lists_is_never_offered_whatever_its_time() {
    let old = row("old", NAME, 100_000, 110_000);
    let next = row("next", NEXT, 500_000, 510_000);
    let files = [file(NEXT, 105_000)];
    let listed = [next.clone(), old.clone()];
    assert_eq!(saved_file(&old, &listed, &files), None);
    assert_eq!(saved_file(&next, &listed, &files), Some(0));
    assert_eq!(saved_file(&old, &listed[1..], &files), Some(0));
}

fn owner<'a>(rows: &'a [DownloadRecord], file: &StoredFile) -> Option<&'a DownloadRecord> {
    let theirs = rows.iter().filter(|row| row.file_name == file.name);
    let during = theirs.filter(|row| file.name != NAME || made_during(row, file));
    during.max_by_key(|row| (row.started_ms, row.id.clone()))
}

#[test]
fn whatever_the_folder_holds_a_row_never_opens_another_rows_file() {
    let spans = [
        (5_000, 15_000),
        (15_500, 25_000),
        (5_000, 40_000),
        (60_000, 70_000),
    ];
    let kinds: Vec<_> = [NAME, NEXT]
        .iter()
        .flat_map(|name| [4_500, 10_000, 15_200, 20_000, 65_000, 99_000].map(|at| file(name, at)))
        .collect();
    let mut tried = 0;
    for mine in spans.map(|(from, to)| row("m", NAME, from, to)) {
        for (first, second) in (0..64).map(|n| (n % 8, n / 8)) {
            let other = |id: &str, n: usize| {
                let (from, to) = spans[n % 4];
                row(id, [NAME, NEXT][n / 4], from, to)
            };
            let rows = [mine.clone(), other("a", first), other("z", second)];
            for a in &kinds {
                for b in &kinds {
                    for files in [vec![a.clone()], vec![a.clone(), b.clone()]] {
                        let case = format!("{mine:?}, {rows:?}, {files:?}");
                        let foreign =
                            |file: &StoredFile| owner(&rows, file).is_some_and(|row| row.id != "m");
                        let open: Vec<_> = files.iter().filter(|f| !foreign(f)).collect();
                        let named = open.iter().filter(|f| f.name == NAME).count();
                        let alike = open.iter().filter(|f| f.name == NEXT);
                        let alike = alike.filter(|f| made_during(&mine, f)).count();
                        let found = saved_file(&mine, &rows, &files).map(|i| &files[i as usize]);
                        match found {
                            Some(found) if found.name == NAME => {
                                assert!(!foreign(found), "{case}");
                                let has_own =
                                    open.iter().any(|f| f.name == NAME && made_during(&mine, f));
                                assert_eq!(made_during(&mine, found), has_own, "{case}");
                            }
                            Some(found) => {
                                assert!(!foreign(found) && made_during(&mine, found), "{case}");
                                assert_eq!((named, alike), (0, 1), "{case}");
                            }
                            None => assert!(named == 0 && alike != 1, "{case}"),
                        }
                        tried += 1;
                    }
                }
            }
        }
    }
    assert_eq!(tried, 4 * 64 * 12 * 12 * 2);
}
