use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Change {
    NoConfig,
    OwnTheme,
    ThemeFile,
    NoThemeFile,
    ThemeSaved,
    #[cfg(unix)]
    ThemesRelinked,
}

const CHANGES: &[Change] = &[
    Change::NoConfig,
    Change::OwnTheme,
    Change::ThemeFile,
    Change::NoThemeFile,
    Change::ThemeSaved,
    #[cfg(unix)]
    Change::ThemesRelinked,
];

#[derive(Clone, Copy, Debug)]
enum Start {
    Empty,
    Themed,
    #[cfg(unix)]
    Linked,
}

const STARTS: &[Start] = &[
    Start::Empty,
    Start::Themed,
    #[cfg(unix)]
    Start::Linked,
];

type Plan = Vec<(usize, Change)>;

struct World {
    config: PathBuf,
    plan: Plan,
    points: usize,
    rounds: usize,
    saves: usize,
    waiting: bool,
}

impl World {
    fn new(root: &Path, start: Start, plan: Plan) -> World {
        let mut world = World {
            config: root.join("own/ardia"),
            plan,
            points: 0,
            rounds: 0,
            saves: 0,
            waiting: false,
        };
        std::fs::create_dir(world.config.join("themes")).unwrap();
        let changes: &[Change] = match start {
            Start::Empty => &[],
            Start::Themed => &[Change::ThemeSaved, Change::ThemeFile],
            #[cfg(unix)]
            Start::Linked => &[Change::ThemesRelinked, Change::ThemeFile],
        };
        for change in changes {
            world.make(*change);
        }
        world
    }

    fn write(&self, at: &Path, text: &str) -> (PathBuf, bool) {
        let new = std::fs::symlink_metadata(at).is_err();
        std::fs::write(at, text).unwrap();
        (at.to_owned(), new)
    }

    fn config_text(&self, theme: &str) -> String {
        format!("{{\"theme\":{theme},\"save\":{}}}", self.saves)
    }

    fn theme_text(&self) -> String {
        let color = format!("\"#0000{:02x}\"", self.saves);
        format!(
            "{{\"dark\":{{\"accent\":{color}}},\"save{}\":1}}",
            self.saves
        )
    }

    fn remove(&self, at: &Path) -> (PathBuf, bool) {
        (at.to_owned(), std::fs::remove_file(at).is_ok())
    }

    fn make(&mut self, change: Change) -> (PathBuf, bool) {
        let config = self.config.join(CONFIG_FILE);
        let theme = self.config.join("themes/dusk.json");
        self.saves += 1;
        match change {
            Change::NoConfig => self.remove(&config),
            Change::OwnTheme => self.write(&config, &self.config_text("null")),
            Change::ThemeFile => self.write(&config, &self.config_text("\"dusk\"")),
            Change::NoThemeFile => self.remove(&theme),
            Change::ThemeSaved => self.write(&theme, &self.theme_text()),
            #[cfg(unix)]
            Change::ThemesRelinked => {
                let themes = self.config.join("themes");
                let root = self.config.ancestors().nth(2).unwrap();
                let target = root.join(format!("themes-{}", self.saves));
                std::fs::create_dir(&target).unwrap();
                self.write(&target.join("dusk.json"), &self.theme_text());
                if !themes.is_symlink() {
                    std::fs::rename(&themes, root.join("themes-before")).unwrap();
                }
                let next = root.join("next");
                std::os::unix::fs::symlink(&target, &next).unwrap();
                std::fs::rename(&next, &themes).unwrap();
                (themes, true)
            }
        }
    }

    fn reaches_the_watch(theme: &ConfigTheme, at: &Path, by_name: bool) -> bool {
        let at = real(at.parent().unwrap()).join(at.file_name().unwrap());
        let watched = theme.watched.lock();
        by_name && watched.names.iter().any(|name| name.starts_with(&at))
            || watched.paths.iter().any(|path| at.starts_with(path))
    }

    fn point(&mut self, theme: &ConfigTheme) {
        let now = self.points;
        self.points += 1;
        for (_, change) in self.plan.clone().iter().filter(|(at, _)| *at == now) {
            let (at, by_name) = self.make(*change);
            self.waiting |= Self::reaches_the_watch(theme, &at, by_name);
        }
    }
}

type Settings = Arc<Mutex<Option<serde_json::Value>>>;

fn open(root: &Path) -> (ConfigTheme, Settings) {
    let theme = ConfigTheme::new(root.join("own/ardia"), || {});
    let settings = Settings::default();
    let read = Arc::clone(&settings);
    theme.on_settings(move |doc| {
        *read.lock() = Some(serde_json::Value::Object(doc.clone()));
        Vec::new()
    });
    (theme, settings)
}

type Shows = (
    Option<ThemeName>,
    Vec<String>,
    Option<crate::config_theme::ThemeRoles>,
    Option<serde_json::Value>,
);

fn shows((theme, settings): &(ConfigTheme, Settings)) -> Shows {
    let there = theme.config_dir.join(CONFIG_FILE).exists();
    (
        theme.shown_name(),
        theme.problems(),
        theme.applied.lock().clone(),
        settings.lock().clone().filter(|_| there),
    )
}

fn walk(start: Start, plan: &Plan) -> usize {
    let (_dir, root) = scratch();
    let opened = open(&root);
    let theme = &opened.0;
    let watcher = Arc::new(FolderWatcher::new(Box::new(|_| {})));
    let open_watches = watcher.open_watches();
    *theme.watch.lock() = Watch::Live(Arc::clone(&watcher));
    let world = Arc::new(Mutex::new(World::new(&root, start, plan.clone())));
    let inside = Arc::clone(&world);
    *theme.at_each_step.lock() = Some(Box::new(move |theme, step| {
        let mut world = inside.lock();
        match step {
            Step::ConfigRead => world.rounds += 1,
            Step::Watched => world.waiting = false,
            Step::ThemeRead | Step::Planned => {}
        }
        world.point(theme);
    }));
    loop {
        world.lock().waiting = false;
        theme.reconcile();
        let mut world = world.lock();
        world.point(theme);
        let fresh = open(&root);
        fresh.0.reconcile();
        assert!(
            world.waiting || shows(&opened) == shows(&fresh),
            "{start:?} {plan:?}: shows {:?}, the files say {:?}",
            shows(&opened),
            shows(&fresh)
        );
        if !world.waiting {
            break;
        }
    }
    watcher.flush();
    assert_eq!(open_watches.load(std::sync::atomic::Ordering::Acquire), 0);
    let world = world.lock();
    let most = 3 + 3 * plan.len();
    assert!(world.rounds <= most, "{start:?} {plan:?}: {}", world.rounds);
    assert!(plan.iter().all(|(at, _)| *at < world.points));
    world.points
}

#[test]
fn no_order_of_reads_saves_and_new_watches_ends_with_a_stale_config() {
    let first: Vec<_> = STARTS
        .iter()
        .flat_map(|start| {
            let points = 0..walk(*start, &Vec::new());
            points.flat_map(move |at| CHANGES.iter().map(move |change| (*start, at, *change)))
        })
        .collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let walked = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                use std::sync::atomic::Ordering::Relaxed;
                while let Some((start, at, change)) = first.get(next.fetch_add(1, Relaxed)) {
                    let one = vec![(*at, *change)];
                    for then in *at..walk(*start, &one) {
                        for second in CHANGES {
                            walk(*start, &vec![(*at, *change), (then, *second)]);
                            walked.fetch_add(1, Relaxed);
                        }
                    }
                }
            });
        }
    });
    let walked = walked.into_inner();
    assert!(walked > 1000, "only {walked} orders");
    println!("{walked} orders of two changes");
}

#[test]
fn a_read_goes_on_for_as_long_as_each_new_watch_is_followed_by_a_change() {
    let changes = [Change::OwnTheme, Change::ThemeFile];
    let (_dir, root) = scratch();
    let opened = open(&root);
    let theme = &opened.0;
    *theme.watch.lock() = Watch::Live(Arc::new(FolderWatcher::new(Box::new(|_| {}))));
    let mut world = World::new(&root, Start::Themed, Vec::new());
    let mut left = 3 * MAX_LINKS + 1;
    *theme.at_each_step.lock() = Some(Box::new(move |_, step| {
        if step == Step::Watched && left > 0 {
            left -= 1;
            world.make(changes[left % 2]);
        }
    }));
    theme.reconcile();
    assert_eq!(theme.shown_name(), Some(ThemeName::Own));
    let fresh = open(&root);
    fresh.0.reconcile();
    assert_eq!(shows(&opened), shows(&fresh));
}
