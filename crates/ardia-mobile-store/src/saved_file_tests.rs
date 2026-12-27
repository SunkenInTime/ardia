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
    let bytes = None;
    StoredFile {
        name,
        made_ms,
        bytes,
    }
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

fn sized(row: DownloadRecord, bytes: i64) -> DownloadRecord {
    DownloadRecord {
        expected_bytes: Some(bytes),
        received_bytes: bytes,
        ..row
    }
}

fn long(file: StoredFile, bytes: i64) -> StoredFile {
    let bytes = Some(bytes);
    StoredFile { bytes, ..file }
}

#[test]
fn a_restored_file_belongs_to_the_row_that_has_its_size() {
    let old = sized(row("old", NAME, 100_000, 110_000), 7);
    let new = sized(row("new", NAME, 500_000, 510_000), 9);
    let listed = [new.clone(), old.clone()];
    for made_ms in [105_000, 505_000, 9_000_000] {
        let files = [long(file(NAME, made_ms), 7)];
        assert_eq!(saved_file(&old, &listed, &files), Some(0), "{made_ms}");
        assert_eq!(saved_file(&new, &listed, &files), None, "{made_ms}");
    }
    let edited = [long(file(NAME, 505_000), 8)];
    assert_eq!(saved_file(&new, &listed, &edited), Some(0));
    assert_eq!(saved_file(&old, &listed, &edited), None);
}

#[test]
fn a_size_that_may_be_wrong_says_nothing() {
    let new = sized(row("new", NAME, 500_000, 510_000), 9);
    let files = [long(file(NAME, 505_000), 7)];
    let old = row("old", NAME, 100_000, 110_000);
    for (expected_bytes, received_bytes) in [(None, 7), (Some(9), 7), (Some(7), 5), (Some(0), 0)] {
        let old = DownloadRecord {
            expected_bytes,
            received_bytes,
            ..old.clone()
        };
        let listed = [new.clone(), old.clone()];
        let case = format!("{expected_bytes:?}, {received_bytes}");
        assert_eq!(saved_file(&new, &listed, &files), Some(0), "{case}");
        assert_eq!(saved_file(&old, &listed, &files), None, "{case}");
    }
    let empty = [long(file(NAME, 505_000), 0)];
    let listed = [new.clone(), sized(old, 0)];
    assert_eq!(saved_file(&new, &listed, &empty), Some(0));
}

#[test]
fn one_row_whose_size_may_be_wrong_leaves_it_to_the_time() {
    let old = sized(row("old", NAME, 100_000, 110_000), 9);
    let new = row("new", NAME, 500_000, 510_000);
    let files = [long(file(NAME, 505_000), 9)];
    let listed = [new.clone(), old.clone()];
    assert_eq!(saved_file(&new, &listed, &files), Some(0));
    assert_eq!(saved_file(&old, &listed, &files), None);
    let third = sized(row("third", NAME, 700_000, 710_000), 7);
    let listed = [third.clone(), new.clone(), old.clone()];
    let opens = [&third, &new, &old].map(|row| saved_file(row, &listed, &files));
    assert_eq!(opens, [None, Some(0), None]);
}

#[test]
fn a_similar_file_with_the_rows_size_wins_over_one_from_its_time() {
    let mine = sized(row("mine", "a b.txt", 100_000, 110_000), 7);
    let files = [
        long(file("a   b.txt", 105_000), 9),
        long(file("a  b.txt", 900_000), 7),
    ];
    let listed = [mine.clone()];
    assert_eq!(saved_file(&mine, &listed, &files), Some(1));
    assert_eq!(saved_file(&mine, &listed, &files[..1]), Some(0));
    let two = [files[1].clone(), files[1].clone()];
    assert_eq!(saved_file(&mine, &listed, &two), None);
    let numbered = [long(file("a b (1).txt", 900_000), 7)];
    assert_eq!(saved_file(&mine, &listed, &numbered), None);
}

#[test]
fn the_time_decides_between_files_that_both_have_the_rows_size() {
    let mine = sized(row("mine", "a b.txt", 100_000, 110_000), 7);
    let listed = [mine.clone()];
    let during = long(file("a  b.txt", 105_000), 7);
    let later = long(file("a   b.txt", 900_000), 7);
    let files = [later, during.clone()];
    assert_eq!(saved_file(&mine, &listed, &files), Some(1));
    let both = [during.clone(), during];
    assert_eq!(saved_file(&mine, &listed, &both), None);
    let mut exact = files.map(|file| StoredFile {
        name: "a b.txt".to_owned(),
        ..file
    });
    assert_eq!(saved_file(&mine, &listed, &exact), Some(1));
    exact[1].bytes = Some(9);
    assert_eq!(saved_file(&mine, &listed, &exact), Some(0));
}

#[test]
fn whatever_files_there_are_the_size_then_the_time_choose_one() {
    fn narrow(files: Vec<&StoredFile>, wanted: impl Fn(&StoredFile) -> bool) -> Vec<&StoredFile> {
        let chosen: Vec<_> = files.iter().copied().filter(|file| wanted(file)).collect();
        if chosen.is_empty() { files } else { chosen }
    }
    let mine = sized(row("mine", "a b.txt", 100_000, 110_000), 7);
    let kind = |n: usize| {
        let name = ["a b.txt", "a  b.txt"][n % 2];
        long(file(name, [105_000, 900_000][n / 2 % 2]), [7, 9][n / 4])
    };
    for n in 0..512 {
        let files = [kind(n % 8), kind(n / 8 % 8), kind(n / 64)];
        let exact = files.iter().any(|file| file.name == "a b.txt");
        let has_size = |file: &StoredFile| file.bytes == Some(7);
        let fits = |file: &StoredFile| made_during(&mine, file);
        let open = files.iter().filter(|file| {
            let own = file.name == "a b.txt";
            own == exact && (own || has_size(file) || fits(file))
        });
        let left = narrow(narrow(open.collect(), has_size), fits);
        let expected = match left.as_slice() {
            [first, ..] if exact || left.len() == 1 => Some(*first),
            _ => None,
        };
        let found = saved_file(&mine, std::slice::from_ref(&mine), &files);
        let found = found.map(|index| &files[index as usize]);
        assert_eq!(found, expected, "{files:?}");
    }
}

#[test]
fn the_size_decides_first_and_then_the_time() {
    let spans = [
        (5_000, 15_000),
        (15_500, 25_000),
        (5_000, 40_000),
        (60_000, 70_000),
    ];
    let row_of = |id: &str, n: usize| {
        let (from, to) = spans[n % 4];
        let row = row(id, "a b.txt", from, to);
        match n / 4 {
            0 => row,
            1 => sized(row, 3),
            _ => sized(row, 7),
        }
    };
    let latest = |rows: &[&DownloadRecord]| {
        let last = rows.iter().max_by_key(|row| (row.started_ms, &row.id));
        last.map(|row| row.id.clone())
    };
    let mut tried = 0;
    for n in 0..12 * 12 * 12 {
        let rows = [
            row_of("a", n % 12),
            row_of("m", n / 12 % 12),
            row_of("z", n / 144),
        ];
        for made_ms in [4_500, 10_000, 15_200, 20_000, 65_000, 99_000] {
            for n in 0..6 {
                let (name, bytes) = (
                    ["a b.txt", "a  b.txt"][n % 2],
                    [None, Some(3), Some(7)][n / 2],
                );
                let made = StoredFile {
                    bytes,
                    ..file(name, made_ms)
                };
                let sure = bytes.is_some() && rows.iter().all(|row| row.expected_bytes.is_some());
                let files = std::slice::from_ref(&made);
                let opens = rows
                    .iter()
                    .filter(|row| saved_file(row, &rows, files).is_some());
                let opens: Vec<_> = opens.map(|row| row.id.clone()).collect();
                let same: Vec<_> = rows
                    .iter()
                    .filter(|row| sure && row.expected_bytes == bytes)
                    .collect();
                let nobodys = same.is_empty();
                let among = if nobodys { rows.iter().collect() } else { same };
                let during: Vec<_> = among
                    .iter()
                    .copied()
                    .filter(|row| made_during(row, &made))
                    .collect();
                let expected = latest(&during).map_or_else(
                    || {
                        let any = !nobodys || made.name == "a b.txt";
                        let all = among.iter().filter(|_| any);
                        all.map(|row| row.id.clone()).collect()
                    },
                    |id| vec![id],
                );
                assert_eq!(opens, expected, "{rows:?}, {made:?}");
                tried += 1;
            }
        }
    }
    assert_eq!(tried, 1728 * 6 * 6);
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
