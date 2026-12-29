use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use parking_lot::Mutex;

use crate::dev_hot_tokens::{OnApplied, reload_windows};
use crate::folder_watch::FolderWatcher;

pub(crate) fn watch_file(path: &Path) {
    let on_applied: OnApplied = Arc::new(|outcome| match outcome {
        Ok(_) => {
            if let Err(problem) = reload_windows() {
                log::warn!("hot tokens: {problem}");
            }
        }
        Err(problem) => log::warn!("hot tokens: {problem}"),
    });
    match Watcher::start(path, on_applied) {
        Ok(watcher) => {
            Box::leak(Box::new(watcher));
        }
        Err(problem) => log::warn!("hot tokens: can't watch {}: {problem}", path.display()),
    }
}

#[derive(PartialEq)]
struct Saved {
    modified: Option<SystemTime>,
    text: String,
}

struct Tokens {
    path: PathBuf,
    last: Mutex<Option<Saved>>,
    on_applied: OnApplied,
}

impl Tokens {
    fn reload(&self) {
        let mut last = self.last.lock();
        let modified = std::fs::metadata(&self.path)
            .and_then(|meta| meta.modified())
            .ok();
        let Ok(text) = std::fs::read_to_string(&self.path) else {
            return;
        };
        let saved = Saved { modified, text };
        if last.as_ref() == Some(&saved) {
            return;
        }
        let outcome = crate::dev_hot_tokens::apply_file_text(&saved.text);
        *last = Some(saved);
        if let Some(outcome) = outcome {
            (self.on_applied)(outcome);
        }
    }
}

pub struct Watcher {
    _folder: FolderWatcher,
}

impl Watcher {
    pub fn start(path: &Path, on_applied: OnApplied) -> io::Result<Watcher> {
        let path = std::path::absolute(path)?;
        let tokens = Arc::new(Tokens {
            path: path.clone(),
            last: Mutex::new(None),
            on_applied,
        });
        let changed = Arc::clone(&tokens);
        let folder = FolderWatcher::new(Box::new(move |_| changed.reload()));
        folder.watch_paths(vec![path]);
        tokens.reload();
        Ok(Watcher { _folder: folder })
    }
}
