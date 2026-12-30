use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use futures::channel::oneshot;
use state::WindowId;
use state::platform::PlatformProfile;

use crate::control_scope::PerScope;
use crate::coordinator::AppCoordinator;

pub type Picked = Result<Option<PathBuf>, String>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PathRequest {
    OpenFile { extensions: Vec<String> },
    OpenFolder,
    Save { name: String },
}

impl PathRequest {
    pub fn open_file(extensions: &[&str]) -> Self {
        Self::OpenFile {
            extensions: extensions.iter().map(|ext| (*ext).to_owned()).collect(),
        }
    }

    pub fn save(name: &str) -> Self {
        Self::Save {
            name: name.to_owned(),
        }
    }

    pub fn open_options(&self) -> Option<gpui::PathPromptOptions> {
        let directories = match self {
            Self::OpenFile { .. } => false,
            Self::OpenFolder => true,
            Self::Save { .. } => return None,
        };
        Some(gpui::PathPromptOptions {
            files: !directories,
            directories,
            multiple: false,
            prompt: None,
        })
    }

    pub fn suggested_name(&self) -> Option<&str> {
        match self {
            Self::Save { name } => Some(name),
            Self::OpenFile { .. } | Self::OpenFolder => None,
        }
    }

    pub fn picker(&self) -> &'static str {
        match self {
            Self::OpenFile { .. } => "file",
            Self::OpenFolder => "folder",
            Self::Save { .. } => "save location",
        }
    }
}

pub fn save_folder() -> PathBuf {
    if PlatformProfile::current()
        .capabilities
        .save_dialog_picks_its_first_folder()
    {
        PathBuf::new()
    } else {
        crate::import::user_home().unwrap_or_default()
    }
}

const STOPPED: &str = "the work stopped";

static WRITING: PerScope<HashMap<PathBuf, oneshot::Receiver<()>>> = PerScope::new();

pub(crate) async fn write_picked(path: PathBuf, text: String) -> Result<PathBuf, String> {
    let (written, writing) = oneshot::channel::<()>();
    let earlier = WRITING.with(|paths| {
        paths.retain(|_, writing| matches!(writing.try_recv(), Ok(None)));
        paths.insert(path.clone(), writing)
    });
    if let Some(earlier) = earlier {
        let _ = earlier.await;
    }
    #[cfg(test)]
    let wait = slow_file_tests::on_schedule(&path);
    crate::counted::prepare_in_background(None, "ardia-picked-write", move || {
        #[cfg(test)]
        wait()?;
        let _written = written;
        std::fs::write(&path, text).map_err(|problem| problem.to_string())?;
        Ok(path)
    })
    .await
    .unwrap_or_else(|_| Err(STOPPED.to_owned()))
}

pub(crate) async fn read_picked<T: Send + 'static>(
    path: PathBuf,
    parse: fn(&str) -> Result<T, String>,
) -> Result<T, String> {
    #[cfg(test)]
    let wait = slow_file_tests::on_schedule(&path);
    crate::counted::prepare_in_background(None, "ardia-picked-read", move || {
        #[cfg(test)]
        wait()?;
        let text = std::fs::read_to_string(&path).map_err(|problem| problem.to_string())?;
        parse(&text)
    })
    .await
    .unwrap_or_else(|_| Err(STOPPED.to_owned()))
}

#[derive(Default)]
pub struct PathPickers {
    next: u64,
    waiting: std::collections::HashMap<u64, oneshot::Sender<Picked>>,
}

impl PathPickers {
    pub fn ask(&mut self) -> (u64, oneshot::Receiver<Picked>) {
        let (answer, reply) = oneshot::channel();
        self.next += 1;
        self.waiting.insert(self.next, answer);
        (self.next, reply)
    }

    pub fn is_waiting(&self, id: u64) -> bool {
        self.waiting.contains_key(&id)
    }

    pub fn take(&mut self, id: u64) -> Option<oneshot::Sender<Picked>> {
        self.waiting.remove(&id)
    }

    pub fn answer(&mut self, id: u64, picked: Picked) -> bool {
        self.take(id)
            .is_some_and(|answer| answer.send(picked).is_ok())
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct OpenFileAsks(Arc<parking_lot::Mutex<HashSet<Option<WindowId>>>>);

impl OpenFileAsks {
    pub(crate) fn ask(&self, window: Option<WindowId>) -> Option<OpenFileAsk> {
        self.0.lock().insert(window.clone()).then(|| OpenFileAsk {
            window,
            asks: self.clone(),
        })
    }
}

#[derive(Debug)]
pub struct OpenFileAsk {
    window: Option<WindowId>,
    asks: OpenFileAsks,
}

impl OpenFileAsk {
    pub fn window(&self) -> Option<&WindowId> {
        self.window.as_ref()
    }
}

impl PartialEq for OpenFileAsk {
    fn eq(&self, other: &Self) -> bool {
        self.window == other.window
    }
}

impl Drop for OpenFileAsk {
    fn drop(&mut self) {
        self.asks.0.lock().remove(&self.window);
    }
}

impl AppCoordinator {
    pub(crate) fn pending_path_picker(&self, id: u64) -> bool {
        self.bridge.lock().path_pickers.is_waiting(id)
    }

    pub(crate) fn answer_path_picker(&self, id: u64, picked: Picked) {
        let waiting = self.bridge.lock().path_pickers.take(id);
        if !waiting.is_some_and(|answer| answer.send(picked).is_ok()) {
            log::debug!("a path picker answered after its asker stopped waiting");
        }
    }
}

#[cfg(test)]
pub(crate) mod slow_file_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use futures::executor::block_on;

    #[test]
    fn a_window_asks_for_files_to_open_once_until_its_answer() {
        let asks = OpenFileAsks::default();
        let (one, other) = (Some(WindowId::new("one")), Some(WindowId::new("other")));
        let first = asks.ask(one.clone()).expect("nothing is open yet");
        assert!(asks.ask(one.clone()).is_none(), "its dialog is still open");
        let elsewhere = asks.ask(other.clone()).expect("another window may ask");
        let nowhere = asks.ask(None).expect("so may the app without one");
        assert!(asks.ask(None).is_none());
        drop(first);
        assert!(asks.ask(other).is_none(), "an answer frees only its window");
        let again = asks.ask(one).expect("it was answered");
        drop((elsewhere, nowhere, again));
        assert!(asks.0.lock().is_empty());
    }

    #[test]
    fn each_request_asks_the_platform_for_one_path_of_its_kind() {
        let file = PathRequest::open_file(&["csv"]).open_options().unwrap();
        assert!(file.files && !file.directories && !file.multiple);
        let folder = PathRequest::OpenFolder.open_options().unwrap();
        assert!(!folder.files && folder.directories && !folder.multiple);
        assert!(PathRequest::save("Bookmarks.html").open_options().is_none());
        assert_eq!(
            PathRequest::save("Bookmarks.html").suggested_name(),
            Some("Bookmarks.html")
        );
        assert_eq!(PathRequest::OpenFolder.suggested_name(), None);
    }

    #[test]
    fn a_picker_answer_reaches_only_the_asker_it_belongs_to() {
        let mut pickers = PathPickers::default();
        let (first, first_reply) = pickers.ask();
        let (second, second_reply) = pickers.ask();
        assert_ne!(first, second);
        assert!(pickers.is_waiting(first) && pickers.is_waiting(second));
        assert!(pickers.answer(second, Ok(Some(PathBuf::from("b.html")))));
        assert!(!pickers.is_waiting(second));
        assert!(!pickers.answer(second, Ok(None)));
        assert!(pickers.answer(first, Ok(None)));
        assert_eq!(block_on(first_reply), Ok(Ok(None)));
        assert_eq!(
            block_on(second_reply),
            Ok(Ok(Some(PathBuf::from("b.html"))))
        );
    }

    #[test]
    fn an_asker_that_stopped_waiting_is_forgotten() {
        let mut pickers = PathPickers::default();
        let (id, reply) = pickers.ask();
        drop(reply);
        assert!(!pickers.answer(id, Ok(None)));
        assert!(!pickers.is_waiting(id));
    }
}
