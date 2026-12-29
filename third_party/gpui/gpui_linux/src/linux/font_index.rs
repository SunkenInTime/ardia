use cosmic_text::{
    FontSystem,
    fontdb::{Database, FaceInfo, ID, Language, Source, Stretch, Style, Weight},
};
use fontconfig_parser::FontConfig;
use futures::channel::oneshot;
use gpui_wgpu::{
    LateFonts,
    font_weights::{font_with_only_a_weight_axis, only_weights_are_compared, weight_range},
    starter_font_files,
};
use memmap2::Mmap;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    env,
    ffi::OsString,
    fs::{self, DirBuilder, DirEntry, FileType, Metadata},
    hash::{DefaultHasher, Hasher},
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt},
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    thread::{self, JoinHandle},
    time::Duration,
};

const FORMAT: &str = "ardia-font-index 2 fontdb 0.23.0";
const LARGEST_INDEX: u64 = 64 << 20;
const LONGEST_WAIT_FOR_EVERY_FONT: Duration = Duration::from_millis(150);
const STRETCHES: [Stretch; 9] = [
    Stretch::UltraCondensed,
    Stretch::ExtraCondensed,
    Stretch::Condensed,
    Stretch::SemiCondensed,
    Stretch::Normal,
    Stretch::SemiExpanded,
    Stretch::Expanded,
    Stretch::ExtraExpanded,
    Stretch::UltraExpanded,
];

type Entries = HashMap<PathBuf, Entry>;

#[derive(Serialize, Deserialize)]
struct Entry {
    stamp: Stamp,
    faces: Vec<Face>,
    #[serde(skip)]
    used: bool,
}

#[derive(PartialEq, Serialize, Deserialize)]
struct Stamp {
    size: u64,
    inode: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

#[derive(Serialize, Deserialize)]
struct Face {
    index: u32,
    families: Vec<(String, bool)>,
    post_script_name: String,
    italic: bool,
    oblique: bool,
    weight: u16,
    stretch: u16,
    monospaced: bool,
    weights: Option<(f32, f32)>,
}

struct FontFile {
    path: PathBuf,
    contents: OnceLock<Option<Mmap>>,
}

struct UnopenedFace {
    file: Arc<FontFile>,
    weight_axis: Vec<u8>,
}

impl FontFile {
    fn new(path: &Path) -> Arc<Self> {
        Arc::new(Self {
            path: path.to_owned(),
            contents: OnceLock::new(),
        })
    }

    fn contents(&self) -> &[u8] {
        let open = || {
            let file = fs::File::open(&self.path).ok()?;
            unsafe { Mmap::map(&file) }.ok()
        };
        self.contents.get_or_init(open).as_deref().unwrap_or(&[])
    }
}

impl AsRef<[u8]> for UnopenedFace {
    fn as_ref(&self) -> &[u8] {
        if only_weights_are_compared() {
            return &self.weight_axis;
        }
        self.file.contents()
    }
}

#[derive(Default)]
struct Scan {
    database: Database,
    entries: Entries,
    seen: HashSet<PathBuf>,
    parsed: usize,
    changed: bool,
}

#[derive(Clone)]
struct InstalledFonts {
    database: Database,
    folders: Vec<PathBuf>,
    locale: String,
    index: Option<PathBuf>,
}

pub(crate) fn font_system(ui_family: &str) -> (FontSystem, Option<LateFonts>) {
    InstalledFonts::configured().launch(
        || starter_font_files(ui_family),
        LONGEST_WAIT_FOR_EVERY_FONT,
        || {},
    )
}

impl InstalledFonts {
    fn configured() -> Self {
        let shared = !cfg!(any(test, debug_assertions));
        let mut database = Database::new();
        Self {
            folders: configure(&mut database),
            database,
            locale: sys_locale::get_locale().unwrap_or_else(|| "en-US".into()),
            index: index_path(|name| env::var_os(name), shared),
        }
    }

    fn launch(
        self,
        starter_files: impl FnOnce() -> Vec<PathBuf>,
        longest_wait: Duration,
        before_scan: impl FnOnce() + Send + 'static,
    ) -> (FontSystem, Option<LateFonts>) {
        let scan = Scan {
            database: self.database.clone(),
            ..Scan::new(self.index.as_deref())
        };
        if scan.entries.is_empty()
            && let Some(launched) =
                self.scan_in_background(starter_files, longest_wait, before_scan)
        {
            return launched;
        }
        let (fonts, entries) = self.read_all(scan);
        if let (Some(index), Some(entries)) = (self.index, entries) {
            let _ = on_worker(move || save(&index, &entries));
        }
        (fonts, None)
    }

    fn scan_in_background(
        &self,
        starter_files: impl FnOnce() -> Vec<PathBuf>,
        longest_wait: Duration,
        before_scan: impl FnOnce() + Send + 'static,
    ) -> Option<(FontSystem, Option<LateFonts>)> {
        let (sender, mut receiver) = oneshot::channel();
        let installed = self.clone();
        on_worker(move || {
            before_scan();
            let scan = Scan {
                database: installed.database.clone(),
                ..Scan::default()
            };
            let (fonts, entries) = installed.read_all(scan);
            let _ = sender.send(fonts);
            if let (Some(index), Some(entries)) = (installed.index, entries) {
                save(&index, &entries);
            }
        })
        .ok()?;
        let in_time = smol::block_on(smol::future::or(
            async { (&mut receiver).await.ok() },
            async {
                smol::Timer::after(longest_wait).await;
                None
            },
        ));
        if let Some(fonts) = in_time {
            return Some((fonts, None));
        }
        let Some(starters) = self.starters(starter_files()) else {
            return Some((smol::block_on(receiver).ok()?, None));
        };
        if let Ok(Some(fonts)) = receiver.try_recv() {
            return Some((fonts, None));
        }
        let late = async move {
            let fonts = receiver.await.ok();
            if fonts.is_none() {
                log::warn!("the installed fonts weren't read, so text keeps its starter fonts");
            }
            fonts
        };
        Some((starters, Some(Box::pin(late))))
    }

    fn read_all(&self, mut scan: Scan) -> (FontSystem, Option<Entries>) {
        for folder in &self.folders {
            scan.folder(folder);
        }
        let (database, entries) = scan.finish();
        let fonts = FontSystem::new_with_locale_and_db(self.locale.clone(), database);
        (fonts, entries)
    }

    fn starters(&self, files: Vec<PathBuf>) -> Option<FontSystem> {
        let mut scan = Scan {
            database: self.database.clone(),
            ..Scan::default()
        };
        let mut chosen = HashSet::new();
        let files = files.into_iter().filter(|file| {
            is_font_file(file)
                && self.folders.iter().any(|folder| file.starts_with(folder))
                && chosen.insert(file.clone())
        });
        for file in files {
            let _ = scan.file(&file);
        }
        let (database, _) = scan.finish();
        let faces: Vec<ID> = database.faces().map(|face| face.id).collect();
        let mut fonts = FontSystem::new_with_locale_and_db(self.locale.clone(), database);
        let draws_latin = |id| {
            let font = fonts.get_font(id, Weight::NORMAL);
            font.is_some_and(|font| font.as_swash().charmap().map('m') != 0)
        };
        faces.into_iter().any(draws_latin).then_some(fonts)
    }
}

fn on_worker(work: impl FnOnce() + Send + 'static) -> io::Result<JoinHandle<()>> {
    thread::Builder::new().name("font-index".into()).spawn(work)
}

fn save(index: &Path, entries: &Entries) {
    if let Err(error) = write(index, entries) {
        log::warn!("the font index wasn't saved: {}", error.kind());
    }
}

fn is_font_file(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|extension| extension.to_str()),
        Some("ttf" | "ttc" | "TTF" | "TTC" | "otf" | "otc" | "OTF" | "OTC")
    )
}

fn index_path(env: impl Fn(&str) -> Option<OsString>, shared: bool) -> Option<PathBuf> {
    let folder = |name| {
        env(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    if env("ARDIA_DATA_DIR").is_some_and(|value| !value.is_empty()) {
        let data = folder("ARDIA_DATA_DIR").filter(|data| data.is_dir())?;
        return Some(data.join("Cache/font-index"));
    }
    if !shared || env("ARDIA_BACKGROUND").is_some_and(|value| !value.is_empty() && value != "0") {
        return None;
    }
    let cache = folder("XDG_CACHE_HOME").or_else(|| Some(folder("HOME")?.join(".cache")))?;
    Some(cache.join("ardia-gpui/font-index"))
}

fn configure(database: &mut Database) -> Vec<PathBuf> {
    let home = env::var("HOME").ok().map(PathBuf::from);
    let mut config = FontConfig::default();
    if let Ok(file) = env::var("FONTCONFIG_FILE") {
        let _ = config.merge_config(&file);
    } else {
        let user = env::var("XDG_CONFIG_HOME").ok().map(PathBuf::from);
        let user = user.or_else(|| Some(home.as_ref()?.join(".config")));
        if !user.is_some_and(|user| {
            let file = user.join("fontconfig/fonts.conf");
            config.merge_config(&file).is_ok()
        }) {
            let _ = config.merge_config("/etc/fonts/local.conf");
        }
        let _ = config.merge_config("/etc/fonts/fonts.conf");
    }
    for alias in &config.aliases {
        let mut names = [&alias.prefer, &alias.accept, &alias.default]
            .into_iter()
            .flatten();
        let Some(name) = names.next() else {
            continue;
        };
        match alias.alias.to_lowercase().as_str() {
            "cursive" => database.set_cursive_family(name),
            "fantasy" => database.set_fantasy_family(name),
            _ => {}
        }
    }
    database.set_monospace_family("Noto Sans Mono");
    database.set_sans_serif_family("Open Sans");
    database.set_serif_family("DejaVu Serif");
    let mut folders: Vec<PathBuf> = config.dirs.into_iter().map(|dir| dir.path).collect();
    if folders.is_empty() {
        let usual = [
            "/usr/share/fonts",
            "/usr/local/share/fonts",
            "~/.fonts",
            "~/.local/share/fonts",
        ];
        folders.extend(usual.map(PathBuf::from));
    }
    let resolve = |folder: PathBuf| match folder.strip_prefix("~") {
        Ok(rest) => Some(home.as_ref()?.join(rest)),
        Err(_) => Some(folder),
    };
    folders.into_iter().filter_map(resolve).collect()
}

impl Scan {
    fn new(index: Option<&Path>) -> Self {
        Self {
            entries: index.and_then(read).unwrap_or_default(),
            ..Self::default()
        }
    }

    fn folder(&mut self, folder: &Path) {
        let Ok(entries) = fs::read_dir(folder) else {
            return;
        };
        for entry in entries.flatten() {
            let Some((path, kind)) = self.unseen(&entry) else {
                continue;
            };
            if kind.is_dir() {
                self.folder(&path);
            } else if kind.is_file()
                && is_font_file(&path)
                && let Err(error) = self.file(&path)
            {
                log::warn!("a font file can't be read: {}", error.kind());
            }
        }
    }

    fn unseen(&mut self, entry: &DirEntry) -> Option<(PathBuf, FileType)> {
        let path = entry.path();
        let kind = entry.file_type().ok()?;
        if !kind.is_symlink() {
            let fresh = self.seen.is_empty() || self.seen.insert(path.clone());
            return fresh.then_some((path, kind));
        }
        let kind = fs::metadata(&path).ok()?.file_type();
        let path = fs::canonicalize(path).ok()?;
        self.seen.insert(path.clone()).then_some((path, kind))
    }

    fn file(&mut self, path: &Path) -> io::Result<()> {
        let stamp = Stamp::from(fs::metadata(path)?);
        if self
            .entries
            .get(path)
            .is_none_or(|entry| entry.stamp != stamp)
        {
            self.parsed += 1;
            let mut parsed = Database::new();
            parsed.load_font_file(path)?;
            let entry = Entry {
                stamp,
                faces: parsed.faces().map(|face| Face::of(face, &parsed)).collect(),
                used: false,
            };
            self.entries.insert(path.to_owned(), entry);
            self.changed |= path.to_str().is_some();
        }
        if let Some(entry) = self.entries.get_mut(path) {
            entry.used = true;
            let file = FontFile::new(path);
            for face in &entry.faces {
                self.database.push_face_info(face.info(&file));
            }
        }
        Ok(())
    }

    fn finish(mut self) -> (Database, Option<Entries>) {
        let known = self.entries.len();
        self.entries.retain(|_, entry| entry.used);
        let changed = self.changed || self.entries.len() != known;
        (self.database, changed.then_some(self.entries))
    }
}

impl From<Metadata> for Stamp {
    fn from(file: Metadata) -> Self {
        Self {
            size: file.size(),
            inode: file.ino(),
            modified: (file.mtime(), file.mtime_nsec()),
            changed: (file.ctime(), file.ctime_nsec()),
        }
    }
}

impl Face {
    fn of(face: &FaceInfo, database: &Database) -> Self {
        let english = |language: &Language| *language == Language::English_UnitedStates;
        let families = face.families.iter();
        Self {
            index: face.index,
            families: families
                .map(|(name, language)| (name.clone(), english(language)))
                .collect(),
            post_script_name: face.post_script_name.clone(),
            italic: face.style == Style::Italic,
            oblique: face.style == Style::Oblique,
            weight: face.weight.0,
            stretch: face.stretch.to_number(),
            monospaced: face.monospaced,
            weights: database.with_face_data(face.id, weight_range).flatten(),
        }
    }

    fn info(&self, file: &Arc<FontFile>) -> FaceInfo {
        let language = |english| match english {
            true => Language::English_UnitedStates,
            false => Language::Unknown,
        };
        let families = self.families.iter();
        let weight_axis = self
            .weights
            .map(|weights| font_with_only_a_weight_axis(self.index, weights));
        let face = UnopenedFace {
            file: Arc::clone(file),
            weight_axis: weight_axis.unwrap_or_default(),
        };
        FaceInfo {
            id: ID::dummy(),
            source: Source::SharedFile(file.path.clone(), Arc::new(face)),
            index: self.index,
            families: families
                .map(|(name, english)| (name.clone(), language(*english)))
                .collect(),
            post_script_name: self.post_script_name.clone(),
            style: match (self.italic, self.oblique) {
                (true, _) => Style::Italic,
                (_, true) => Style::Oblique,
                _ => Style::Normal,
            },
            weight: Weight(self.weight),
            stretch: STRETCHES[usize::from(self.stretch.clamp(1, 9)) - 1],
            monospaced: self.monospaced,
        }
    }
}

fn header(body: &[u8]) -> String {
    let mut hasher = DefaultHasher::new();
    hasher.write(body);
    format!("{FORMAT} {:016x}\n", hasher.finish())
}

fn read(index: &Path) -> Option<Entries> {
    let file = fs::symlink_metadata(index).ok()?;
    if !file.is_file() || file.len() > LARGEST_INDEX {
        return None;
    }
    let bytes = fs::read(index).ok()?;
    let start = bytes.iter().position(|byte| *byte == b'\n')? + 1;
    let (found, body) = bytes.split_at(start);
    if found != header(body).as_bytes() {
        return None;
    }
    let entries: Vec<(PathBuf, Entry)> = serde_json::from_slice(body).ok()?;
    Some(entries.into_iter().collect())
}

fn write(index: &Path, entries: &Entries) -> io::Result<()> {
    let named = entries.iter().filter(|(path, _)| path.to_str().is_some());
    let body = serde_json::to_vec(&named.collect::<Vec<_>>())?;
    let folder = index.parent().ok_or(io::ErrorKind::InvalidInput)?;
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)?;
    let mut file = tempfile::NamedTempFile::new_in(folder)?;
    file.write_all(header(&body).as_bytes())?;
    file.write_all(&body)?;
    file.persist(index)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux::CosmicTextSystem;
    use cosmic_text::{Attrs, fontdb::Family};
    use gpui::{
        FontId, FontRun, FontStyle, FontWeight, PlatformTextSystem as _, RenderGlyphParams, point,
        px,
    };
    use gpui_wgpu::font_weights::match_faces;
    use std::{os::unix::fs::symlink, sync::mpsc};

    const FONTS: [(&str, &[u8]); 7] = [
        ("Arabic", include_bytes!("../../tests/fonts/Arabic.ttf")),
        ("Han", include_bytes!("../../tests/fonts/Han.ttf")),
        ("Kana", include_bytes!("../../tests/fonts/Kana.ttf")),
        ("Mono", include_bytes!("../../tests/fonts/Mono.ttf")),
        ("Primary", include_bytes!("../../tests/fonts/Primary.ttf")),
        ("Static", include_bytes!("../../tests/fonts/Static.ttf")),
        ("Thai", include_bytes!("../../tests/fonts/Thai.ttf")),
    ];

    fn font(name: &str) -> &'static [u8] {
        FONTS.iter().find(|(known, _)| *known == name).unwrap().1
    }

    fn collection(fonts: &[&[u8]]) -> Vec<u8> {
        let number =
            |bytes: &[u8], at: usize| u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap());
        let mut starts = Vec::new();
        let mut contents = Vec::new();
        for font in fonts {
            let start = 12 + 4 * fonts.len() as u32 + contents.len() as u32;
            let mut font = font.to_vec();
            for table in 0..usize::from(u16::from_be_bytes([font[4], font[5]])) {
                let at = 12 + 16 * table + 8;
                let offset = number(&font, at) + start;
                font[at..at + 4].copy_from_slice(&offset.to_be_bytes());
            }
            starts.extend(start.to_be_bytes());
            font.resize(font.len().next_multiple_of(4), 0);
            contents.extend(font);
        }
        let count = (fonts.len() as u32).to_be_bytes();
        [
            b"ttcf".as_slice(),
            &[0, 1, 0, 0],
            &count,
            &starts,
            &contents,
        ]
        .concat()
    }

    fn fixture() -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        for folder in ["fonts/nested", "elsewhere"] {
            fs::create_dir_all(root.path().join(folder)).unwrap();
        }
        for (name, path) in [
            ("Primary", "fonts/Primary.ttf"),
            ("Static", "fonts/nested/Static.ttf"),
            ("Mono", "fonts/nested/Mono.TTF"),
            ("Han", "elsewhere/Han.ttf"),
            ("Thai", "elsewhere/Thai.ttf"),
            ("Kana", "fonts/ignored.woff"),
        ] {
            fs::write(root.path().join(path), font(name)).unwrap();
        }
        let several = collection(&["Primary", "Static", "Mono"].map(font));
        fs::write(root.path().join("fonts/Several.ttc"), several).unwrap();
        fs::write(root.path().join("fonts/broken.ttf"), "not a font").unwrap();
        for (target, link) in [
            ("elsewhere", "fonts/linked"),
            ("elsewhere/Thai.ttf", "fonts/Thai.ttf"),
            ("fonts", "elsewhere/loop"),
        ] {
            symlink(root.path().join(target), root.path().join(link)).unwrap();
        }
        root
    }

    const FIXTURE_FILES: usize = 7;

    fn describe(database: &Database) -> Vec<String> {
        let faces = database.faces().map(|face| {
            let mut face = face.clone();
            if let Source::SharedFile(path, _) = &face.source {
                face.source = Source::File(path.clone());
            }
            for (_, language) in &mut face.families {
                if *language != Language::English_UnitedStates {
                    *language = Language::Unknown;
                }
            }
            format!("{face:?}")
        });
        faces.collect()
    }

    fn load(root: &Path) -> (Database, usize) {
        let index = root.join("cache/index");
        let mut scan = Scan::new(Some(&index));
        scan.folder(&root.join("fonts"));
        let parsed = scan.parsed;
        let (database, entries) = scan.finish();
        if let Some(entries) = entries {
            let _ = write(&index, &entries);
        }
        (database, parsed)
    }

    #[track_caller]
    fn check(root: &Path, expected_parses: usize) {
        let mut full = Database::new();
        full.load_fonts_dir(root.join("fonts"));
        let (database, parsed) = load(root);
        assert_eq!(describe(&database), describe(&full));
        assert_eq!(parsed, expected_parses);
    }

    #[test]
    fn unchanged_fonts_are_never_parsed_again() {
        let root = fixture();
        check(root.path(), FIXTURE_FILES);
        check(root.path(), 0);
    }

    #[test]
    fn added_replaced_and_removed_fonts_are_noticed() {
        let root = fixture();
        let primary = root.path().join("fonts/Primary.ttf");
        check(root.path(), FIXTURE_FILES);
        fs::write(root.path().join("fonts/Arabic.ttf"), font("Arabic")).unwrap();
        check(root.path(), 1);
        let old = fs::metadata(&primary).unwrap();
        let mut other = font("Static").to_vec();
        other.resize(old.len() as usize, 0);
        let replacement = root.path().join("replacement");
        fs::write(&replacement, other).unwrap();
        let file = fs::File::options().write(true).open(&replacement).unwrap();
        file.set_modified(old.modified().unwrap()).unwrap();
        fs::rename(&replacement, &primary).unwrap();
        check(root.path(), 1);
        fs::remove_file(&primary).unwrap();
        check(root.path(), 0);
        assert!(
            !read(&root.path().join("cache/index"))
                .unwrap()
                .contains_key(&primary)
        );
    }

    #[test]
    fn an_unusable_index_falls_back_to_a_full_scan() {
        let root = fixture();
        let index = root.path().join("cache/index");
        check(root.path(), FIXTURE_FILES);
        let good = fs::read(&index).unwrap();
        let mut damaged = good.clone();
        let last = damaged.len() - 9;
        damaged[last] ^= 1;
        let older = String::from_utf8(good.clone())
            .unwrap()
            .replacen("index 2", "index 1", 1);
        for bad in [
            &good[..good.len() / 2],
            &damaged,
            older.as_bytes(),
            b"",
            b"\n",
            b"\xff",
        ] {
            fs::write(&index, bad).unwrap();
            check(root.path(), FIXTURE_FILES);
            check(root.path(), 0);
        }
        fs::remove_file(&index).unwrap();
        check(root.path(), FIXTURE_FILES);
    }

    #[test]
    fn a_cache_that_cannot_be_written_loses_no_font() {
        let root = fixture();
        fs::write(root.path().join("cache"), "a file, not a folder").unwrap();
        check(root.path(), FIXTURE_FILES);
        check(root.path(), FIXTURE_FILES);
    }

    #[test]
    fn saves_replace_a_link_and_never_show_a_partial_index() {
        let root = fixture();
        let index = root.path().join("cache/index");
        let target = root.path().join("precious");
        check(root.path(), FIXTURE_FILES);
        fs::rename(&index, &target).unwrap();
        let before = fs::read(&target).unwrap();
        symlink(&target, &index).unwrap();
        check(root.path(), FIXTURE_FILES);
        assert_eq!(fs::read(&target).unwrap(), before);
        assert!(fs::symlink_metadata(&index).unwrap().is_file());
        let entries = read(&index).unwrap();
        thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| (0..25).for_each(|_| write(&index, &entries).unwrap()));
            }
            for _ in 0..100 {
                assert_eq!(read(&index).unwrap().len(), FIXTURE_FILES);
            }
        });
        assert_eq!(fs::read_dir(root.path().join("cache")).unwrap().count(), 1);
    }

    #[test]
    fn the_font_system_matches_cosmic_text() {
        if env::var_os("FONT_INDEX_TEST").is_none() {
            let root = fixture();
            let config = root.path().join("fonts.conf");
            let text = "<fontconfig><dir>~/fonts</dir><dir>~/elsewhere</dir>\
                <alias><family>cursive</family><prefer><family>Hand</family></prefer></alias>\
                <alias><family>Fantasy</family><default><family>Dragon</family></default></alias>\
                <alias><family>monospace</family><accept><family>Mono</family></accept></alias>\
                </fontconfig>";
            fs::write(&config, text).unwrap();
            let output = std::process::Command::new(env::current_exe().unwrap())
                .args([
                    "--exact",
                    "linux::font_index::tests::the_font_system_matches_cosmic_text",
                ])
                .env("FONT_INDEX_TEST", "1")
                .env("FONTCONFIG_FILE", config)
                .env("HOME", root.path())
                .env("ARDIA_DATA_DIR", root.path())
                .env("LANG", "de_DE.UTF-8")
                .output()
                .unwrap();
            let text = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success() && text.contains("1 passed"),
                "{text}"
            );
            return;
        }
        let expected = FontSystem::new();
        for _ in 0..2 {
            let (actual, late) =
                InstalledFonts::configured().launch(Vec::new, Duration::ZERO, || {});
            assert!(late.is_none());
            assert_eq!(actual.locale(), expected.locale());
            assert_eq!(describe(actual.db()), describe(expected.db()));
            for family in [
                Family::Serif,
                Family::SansSerif,
                Family::Cursive,
                Family::Fantasy,
                Family::Monospace,
            ] {
                assert_eq!(
                    actual.db().family_name(&family),
                    expected.db().family_name(&family)
                );
            }
        }
        assert_eq!(expected.db().family_name(&Family::Fantasy), "Dragon");
    }

    #[test]
    fn only_an_installed_app_uses_the_shared_cache() {
        let data = tempfile::tempdir().unwrap();
        let data = data.path().to_str().unwrap();
        let path = |shared, values: &[(&str, &str)]| {
            let value = |name: &str| values.iter().find(|(key, _)| *key == name);
            index_path(|name| value(name).map(|(_, value)| value.into()), shared)
        };
        let home = ("HOME", "/home/a");
        let shared = Some(PathBuf::from("/home/a/.cache/ardia-gpui/font-index"));
        assert_eq!(path(true, &[home]), shared);
        assert_eq!(path(true, &[home, ("XDG_CACHE_HOME", "relative")]), shared);
        assert_eq!(
            path(true, &[home, ("XDG_CACHE_HOME", "/cache")]),
            Some("/cache/ardia-gpui/font-index".into())
        );
        assert_eq!(path(false, &[home]), None);
        assert_eq!(path(true, &[home, ("ARDIA_BACKGROUND", "1")]), None);
        assert_eq!(
            path(true, &[home, ("ARDIA_DATA_DIR", "/missing/folder")]),
            None
        );
        for shared in [true, false] {
            assert_eq!(
                path(
                    shared,
                    &[home, ("ARDIA_BACKGROUND", "1"), ("ARDIA_DATA_DIR", data)]
                ),
                Some(Path::new(data).join("Cache/font-index"))
            );
        }
    }

    fn full_scan(root: &Path) -> Database {
        let mut full = Database::new();
        full.load_fonts_dir(root.join("fonts"));
        full
    }

    fn systems(databases: [Database; 2]) -> [FontSystem; 2] {
        databases.map(|database| FontSystem::new_with_locale_and_db("en-US".into(), database))
    }

    fn opened(root: &Path) -> Vec<String> {
        let maps = fs::read_to_string("/proc/self/maps").unwrap();
        let mut names: Vec<String> = maps
            .lines()
            .filter_map(|line| Path::new(line.split_once(root.to_str()?)?.1).file_stem())
            .map(|name| name.to_string_lossy().into_owned())
            .collect();
        names.sort();
        names.dedup();
        names
    }

    #[track_caller]
    fn check_matches([mut full, mut indexed]: [FontSystem; 2]) {
        for family in [
            Family::Name("Ardia Test Primary"),
            Family::SansSerif,
            Family::Monospace,
        ] {
            for weight in [1, 100, 350, 400, 401, 500, 600, 700, 701, 900, 1_000] {
                for style in [Style::Normal, Style::Italic] {
                    let attrs = Attrs::new()
                        .family(family)
                        .weight(Weight(weight))
                        .style(style);
                    match_faces(&mut indexed, &attrs);
                    let [full, indexed] = [&mut full, &mut indexed]
                        .map(|system| format!("{:?}", system.get_font_matches(&attrs)));
                    assert!(full == indexed, "{attrs:?}: {full} became {indexed}");
                }
            }
        }
    }

    #[test]
    fn the_index_matches_faces_as_their_files_would() {
        let root = fixture();
        for _ in 0..2 {
            check_matches(systems([full_scan(root.path()), load(root.path()).0]));
        }
    }

    #[test]
    fn every_installed_font_is_matched_as_before() {
        let mut scan = Scan::new(None);
        for folder in configure(&mut scan.database) {
            scan.folder(&folder);
        }
        let mut full = Database::new();
        full.load_system_fonts();
        configure(&mut full);
        println!("{} installed faces", full.len());
        assert_eq!(scan.database.len(), full.len());
        check_matches(systems([full, scan.database]));
    }

    fn text_systems(root: &Path) -> [CosmicTextSystem; 2] {
        load(root);
        let texts = systems([full_scan(root), load(root).0])
            .map(|system| CosmicTextSystem::with_font_system(system, "Ardia Test Primary"));
        assert_eq!(opened(root), Vec::<String>::new());
        texts
    }

    #[track_caller]
    fn check_layout(texts: &[CosmicTextSystem; 2], text: &str, len: usize, font: &gpui::Font) {
        let [full, indexed] = texts.each_ref().map(|system| {
            let font_id = system.font_id(font).unwrap();
            let line = system.layout_line(text, px(14.), &[FontRun { len, font_id }]);
            format!("{line:?}")
        });
        assert_eq!(full, indexed, "{text:?} at {:?}", font.weight);
    }

    #[test]
    fn text_is_drawn_with_the_same_fonts_and_opens_no_others() {
        let fonts = [FontWeight::NORMAL, FontWeight::SEMIBOLD, FontWeight::BOLD].map(|weight| {
            let mut font = gpui::font("Ardia Test Primary");
            font.weight = weight;
            font
        });
        let family = ["Primary", "Several"];
        let regular = ["Mono", "Primary", "Several"];
        let mut opened_others = Vec::new();
        for font in &fonts {
            for (text, len, may_open) in [
                ("", 0, &regular[..]),
                (" ", 1, &family[..]),
                ("\t", 1, &family[..]),
                ("Im I", 3, &regular[..]),
            ] {
                let root = fixture();
                let texts = text_systems(root.path());
                check_layout(&texts, text, len, font);
                let mut others = opened(root.path());
                others.retain(|name| !may_open.contains(&name.as_str()));
                if !others.is_empty() {
                    opened_others.push((text, others));
                }
            }
        }
        assert!(opened_others.is_empty(), "{opened_others:?}");
        let root = fixture();
        let texts = text_systems(root.path());
        for font in &fonts {
            for system in &texts {
                let font_id = system.font_id(font).unwrap();
                system.font_metrics(font_id);
                system.prewarm_fonts(&[font_id]);
            }
            assert_eq!(opened(root.path()), family);
        }
        for (text, expected) in [
            ("ImI", vec!["Primary", "Several"]),
            ("I中m", vec!["Han", "Primary", "Several"]),
        ] {
            for font in &fonts {
                check_layout(&texts, text, text.len(), font);
                assert_eq!(opened(root.path()), expected);
            }
        }
    }

    #[test]
    fn a_weight_range_survives_the_font_that_holds_only_its_axis() {
        let several = collection(&["Primary", "Static", "Mono"].map(font));
        let ranges = [Some((400., 700.)), None, Some((400., 700.))];
        for (face, range) in ranges.into_iter().enumerate() {
            assert_eq!(weight_range(&several, face as u32), range);
        }
        for face in [0, 1, 7] {
            for range in [(1., 1_000.), (100., 900.), (399.5, 400.25)] {
                let axis = font_with_only_a_weight_axis(face, range);
                assert_eq!(weight_range(&axis, face), Some(range), "face {face}");
            }
        }
        assert_eq!(weight_range(&[], 0), None);
    }

    #[test]
    fn launch_never_builds_the_full_scan() {
        let launch = include_str!("platform.rs");
        assert!(launch.contains("font_index::font_system("));
        for scan in ["CosmicTextSystem::new(", "FontSystem::new("] {
            assert!(!launch.contains(scan), "{scan} parses every installed font");
        }
        let root = fixture();
        let (text, _scan) = launch_with_a_held_scan(root.path());
        assert_eq!(opened(root.path()), ["Primary"]);
        assert_eq!(text.all_font_names(), ["Ardia Test Primary"]);
    }

    fn launch_with_a_held_scan(root: &Path) -> (Arc<CosmicTextSystem>, mpsc::Sender<()>) {
        let installed = InstalledFonts {
            database: Database::new(),
            folders: vec![root.join("fonts")],
            locale: "en-US".into(),
            index: None,
        };
        let (release, held) = mpsc::channel();
        let (fonts, late) = installed.launch(
            || vec![root.join("fonts/Primary.ttf")],
            Duration::ZERO,
            move || held.recv().unwrap(),
        );
        assert!(late.is_some());
        let text = CosmicTextSystem::with_font_system(fonts, "Ardia Test Primary");
        (Arc::new(text.with_late_fonts(late)), release)
    }

    fn test_fonts() -> Vec<gpui::Font> {
        let mut fonts = Vec::new();
        for family in ["Primary", "Mono", "Static"] {
            for weight in [FontWeight::NORMAL, FontWeight::SEMIBOLD, FontWeight::BOLD] {
                for style in [FontStyle::Normal, FontStyle::Italic] {
                    let mut font = gpui::font(format!("Ardia Test {family}"));
                    font.weight = weight;
                    font.style = style;
                    fonts.push(font);
                }
            }
        }
        fonts
    }

    fn drawn(text: &CosmicTextSystem, sample: &str, font_id: FontId) -> String {
        let len = sample.len();
        let line = text.layout_line(sample, px(32.), &[FontRun { len, font_id }]);
        let runs = line.runs.iter().map(|run| {
            let params = RenderGlyphParams {
                font_id: run.font_id,
                glyph_id: run.glyphs[0].id,
                font_size: px(32.),
                subpixel_variant: point(0, 0),
                scale_factor: 1.,
                is_emoji: false,
                subpixel_rendering: false,
                dilation: 0,
            };
            let bounds = text.glyph_raster_bounds(&params);
            let pixels = bounds.and_then(|bounds| text.rasterize_glyph(&params, bounds));
            let pixels = pixels.ok();
            let face = text.font_weight_and_style(run.font_id).unwrap();
            format!("{face:?} {:?} {pixels:?}", run.glyphs)
        });
        let runs: Vec<String> = runs.collect();
        format!(
            "{:?} {:?} {:?} {runs:?}",
            line.width, line.ascent, line.descent
        )
    }

    #[test]
    fn late_fonts_match_a_full_scan_and_keep_the_fonts_in_use() {
        let root = fixture();
        fs::remove_file(root.path().join("fonts/Several.ttc")).unwrap();
        let (text, scan) = launch_with_a_held_scan(root.path());
        let fonts = test_fonts();
        let in_use: Vec<(FontId, String)> = fonts
            .iter()
            .map(|font| text.font_id(font).unwrap())
            .map(|font_id| (font_id, drawn(&text, "ImI", font_id)))
            .collect();
        scan.send(()).unwrap();
        assert!(smol::block_on(text.clone().install_late_fonts().unwrap()));
        assert!(text.clone().install_late_fonts().is_none());
        for (font_id, before) in &in_use {
            assert!(drawn(&text, "ImI", *font_id) == *before, "{font_id:?}");
        }
        let full = FontSystem::new_with_locale_and_db("en-US".into(), full_scan(root.path()));
        let full = CosmicTextSystem::with_font_system(full, "Ardia Test Primary");
        assert_eq!(text.all_font_names(), full.all_font_names());
        for font in &fonts {
            let font_id = text.font_id(font).unwrap();
            assert!(in_use.iter().all(|(old, _)| *old != font_id));
            for sample in ["ImI", "I中m", "Iก"] {
                let expected = drawn(&full, sample, full.font_id(font).unwrap());
                assert!(
                    drawn(&text, sample, font_id) == expected,
                    "{sample} {font:?}"
                );
            }
        }
    }

    #[test]
    fn text_keeps_its_starter_fonts_when_the_scan_dies_or_misses_them() {
        for scan_dies in [true, false] {
            let root = fixture();
            let (text, scan) = launch_with_a_held_scan(root.path());
            let font_id = text.font_id(&gpui::font("Ardia Test Mono")).unwrap();
            let before = drawn(&text, "ImI", font_id);
            if scan_dies {
                drop(scan);
            } else {
                fs::remove_dir_all(root.path().join("fonts")).unwrap();
                scan.send(()).unwrap();
            }
            let installed = smol::block_on(text.clone().install_late_fonts().unwrap());
            assert_eq!(installed, !scan_dies);
            assert!(drawn(&text, "ImI", font_id) == before);
            assert!(text.font_id(&gpui::font("Ardia Test Primary")).is_ok());
        }
    }

    #[test]
    fn the_format_names_the_fontdb_that_parsed_the_faces() {
        let lock = include_str!("../../../../../Cargo.lock");
        let cosmic = lock
            .split("[[package]]")
            .find(|entry| entry.contains("name = \"cosmic-text\""));
        let version = FORMAT.split_once("fontdb").unwrap().1;
        assert!(
            cosmic.unwrap().contains(&format!("\"fontdb{version}\"")),
            "fontdb changed: compare Scan and configure with its load_system_fonts, then update FORMAT"
        );
    }
}
