use std::collections::VecDeque;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ardia_state::{ProfileId, TabId, WindowId};
use ardia_ui::popovers::toast::{CAPTURE_SAVE_ACTION, REVEAL_ACTION};
use jiff::tz::TimeZone;
use serde_json::Value;

use crate::coordinator::AppCoordinator;

pub const SAVED_TITLE: &str = "Capture saved";
pub const SAVE_FAILED: &str = "Couldn't save the capture";
const SAVED_SYMBOL: &str = "photo";
const KEPT_FOR_MS: i64 = 60_000;
const MOST_KEPT: usize = 6;

#[derive(Clone)]
pub struct CaptureSource {
    pub profile: ProfileId,
    pub url: String,
}

#[derive(Clone)]
pub struct KeptCapture {
    pub png: Arc<Vec<u8>>,
    pub profile: ProfileId,
    pub url: String,
    pub window: WindowId,
}

#[derive(Default)]
pub struct Kept {
    items: VecDeque<(u64, i64, KeptCapture)>,
    last: u64,
}

impl Kept {
    pub fn keep(&mut self, capture: KeptCapture, now: i64) -> u64 {
        self.forget_old(now);
        self.last += 1;
        self.items.push_back((self.last, now, capture));
        while self.items.len() > MOST_KEPT {
            self.items.pop_front();
        }
        self.last
    }

    pub fn get(&mut self, id: u64, now: i64) -> Option<KeptCapture> {
        self.forget_old(now);
        self.items
            .iter()
            .find(|(kept, _, _)| *kept == id)
            .map(|(_, _, capture)| capture.clone())
    }

    fn forget_old(&mut self, now: i64) {
        self.items.retain(|(_, at, _)| now - at < KEPT_FOR_MS);
    }
}

pub fn capture_file_name(url: &str, at_ms: i64) -> String {
    let host = ardia_state::omnibox::url::host_of(url);
    let host = if host.is_empty() {
        "Page".to_owned()
    } else {
        ardia_state::omnibox::url::display_host(&host)
    };
    jiff::tz::reset_system_time_zone_cache();
    let taken = taken_at(at_ms, TimeZone::system());
    format!("Capture {host} {taken}")
}

fn taken_at(at_ms: i64, zone: TimeZone) -> String {
    jiff::Timestamp::from_millisecond(at_ms)
        .map_or(jiff::ZonedDateTime::UNIX_EPOCH, |at| {
            at.to_zoned_datetime(zone)
        })
        .strftime("%Y-%m-%d at %H.%M.%S")
        .to_string()
}

fn safe_base(name: &str) -> String {
    name.replace('/', "-").replace(':', ".")
}

pub fn write_unique(folder: &Path, name: &str, png: &[u8]) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(folder)?;
    let base = safe_base(name);
    for copy in 1..10_000 {
        let file = if copy == 1 {
            folder.join(format!("{base}.png"))
        } else {
            folder.join(format!("{base} {copy}.png"))
        };
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&file)
        {
            Ok(mut out) => {
                if let Err(problem) = out.write_all(png) {
                    drop(out);
                    let _ = std::fs::remove_file(&file);
                    return Err(problem);
                }
                return Ok(file);
            }
            Err(problem) if problem.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(problem) => return Err(problem),
        }
    }
    Err(std::io::Error::other("no free name for the capture"))
}

impl AppCoordinator {
    pub(crate) fn capture_source(&self, tab: &TabId) -> Option<CaptureSource> {
        let state = self.store.snapshot();
        let listed = state.tab(tab.as_str())?;
        Some(CaptureSource {
            profile: listed.profile_id.clone(),
            url: listed.url.clone(),
        })
    }

    pub(crate) fn keep_capture(
        &self,
        window: &WindowId,
        source: Option<CaptureSource>,
        png: Vec<u8>,
    ) -> Option<String> {
        let source = source?;
        let capture = KeptCapture {
            png: Arc::new(png),
            profile: source.profile,
            url: source.url,
            window: window.clone(),
        };
        let id = self
            .bridge
            .lock()
            .capture
            .kept
            .keep(capture, ardia_state::store::now_ms());
        Some(format!("{CAPTURE_SAVE_ACTION}{id}"))
    }

    pub(crate) fn capture_toast_command(&self, command: &str) -> bool {
        let Some(id) = command
            .strip_prefix(CAPTURE_SAVE_ACTION)
            .and_then(|id| id.parse::<u64>().ok())
        else {
            return false;
        };
        self.save_capture(id);
        true
    }

    fn save_capture(&self, id: u64) {
        let consent = crate::counted::token();
        let now = ardia_state::store::now_ms();
        let Some(kept) = self.bridge.lock().capture.kept.get(id, now) else {
            return;
        };
        let (Some(engine), Some(dir)) = (self.engine(), self.service_profile_dir(&kept.profile))
        else {
            self.capture_toast(
                &kept.window,
                SAVE_FAILED.to_owned(),
                super::FAILED_SYMBOL,
                None,
            );
            return;
        };
        let reply = ardia_engine::Services::new(engine.as_ref(), &dir)
            .downloads()
            .settings();
        let me = self.weak();
        self.spawn_under(consent.clone(), async move {
            let folder = reply
                .await
                .ok()
                .as_ref()
                .and_then(|settings| settings.get("folder"))
                .and_then(Value::as_str)
                .filter(|folder| !folder.is_empty())
                .map(PathBuf::from);
            let Some(me) = me.upgrade() else {
                return;
            };
            let Some(folder) = folder else {
                me.capture_toast(
                    &kept.window,
                    SAVE_FAILED.to_owned(),
                    super::FAILED_SYMBOL,
                    None,
                );
                return;
            };
            let name = capture_file_name(&kept.url, now);
            let weak = me.weak();
            let window = kept.window.clone();
            let png = Arc::clone(&kept.png);
            let counted = consent.clone();
            let started = crate::counted::thread_under("ardia-capture-save", consent, move || {
                let written = write_unique(&folder, &name, &png);
                if let Some(me) = weak.upgrade() {
                    me.post_under(counted.clone(), move |me| {
                        me.capture_saved(&window, written, counted)
                    });
                }
            });
            if started.is_err() {
                me.capture_toast(
                    &kept.window,
                    SAVE_FAILED.to_owned(),
                    super::FAILED_SYMBOL,
                    None,
                );
            }
        });
    }

    fn capture_saved(
        &self,
        window: &WindowId,
        written: std::io::Result<PathBuf>,
        consent: crate::counted::Token,
    ) {
        match written {
            Ok(path) => {
                ardia_telemetry::counts::add_for(consent.as_ref(), super::SAVED, 1);
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let reveal = format!("{REVEAL_ACTION}{}", path.display());
                self.capture_toast(
                    window,
                    format!("{SAVED_TITLE}\n{name}"),
                    SAVED_SYMBOL,
                    Some(reveal),
                );
            }
            Err(problem) => {
                log::debug!("the capture wasn't saved: {problem}");
                self.capture_toast(window, SAVE_FAILED.to_owned(), super::FAILED_SYMBOL, None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_capture_is_named_for_the_moment_in_its_zone() {
        let utc = |at_ms| taken_at(at_ms, TimeZone::UTC);
        assert_eq!(utc(1_797_766_521_123), "2026-12-20 at 11.35.21");
        assert_eq!(utc(0), "1970-01-01 at 00.00.00");
        assert_eq!(utc(-1), "1969-12-31 at 23.59.59");
        let new_york = TimeZone::posix("EST5EDT,M3.2.0,M11.1.0").expect("a POSIX zone");
        let there = |at_ms| taken_at(at_ms, new_york.clone());
        assert_eq!(there(1_797_766_521_123), "2026-12-20 at 06.35.21");
        assert_eq!(there(1_772_953_199_999), "2026-03-08 at 01.59.59");
        assert_eq!(there(1_772_953_200_000), "2026-03-08 at 03.00.00");
        assert_eq!(there(1_793_512_799_999), "2026-11-01 at 01.59.59");
        assert_eq!(there(1_793_512_800_000), "2026-11-01 at 01.00.00");
    }

    #[test]
    fn a_moment_out_of_range_is_named_for_the_epoch() {
        let west = TimeZone::posix("EST5").expect("a POSIX zone");
        for at_ms in [i64::MIN, i64::MAX] {
            assert_eq!(taken_at(at_ms, west.clone()), "1970-01-01 at 00.00.00");
        }
    }

    #[test]
    fn this_build_can_look_up_the_system_time_zone() {
        let zone = TimeZone::try_system_with_tz_env(Some(b"America/New_York"))
            .expect("jiff is built with the system zone and a zone database");
        assert_eq!(taken_at(1_797_766_521_123, zone), "2026-12-20 at 06.35.21");
        let native = TimeZone::try_system_with_tz_env(None);
        assert!(
            native.is_ok(),
            "this computer's own zone is found without TZ: {native:?}"
        );
    }

    fn kept(url: &str) -> KeptCapture {
        KeptCapture {
            png: Arc::new(vec![1, 2, 3]),
            profile: ProfileId::new("default"),
            url: url.to_owned(),
            window: WindowId::new("w1"),
        }
    }

    #[test]
    fn a_capture_is_kept_for_a_minute_and_at_most_six() {
        let mut captures = Kept::default();
        let first = captures.keep(kept("https://a.example/"), 0);
        assert!(captures.get(first, 59_999).is_some());
        assert!(captures.get(first, 60_000).is_none());
        let ids: Vec<u64> = (0..7)
            .map(|i| captures.keep(kept("https://a.example/"), 100_000 + i))
            .collect();
        assert!(captures.get(ids[0], 100_010).is_none());
        assert!(captures.get(ids[6], 100_010).is_some());
    }

    #[test]
    fn the_file_name_names_the_host_and_the_local_time() {
        let name = capture_file_name("https://www.example.com/path", 0);
        assert!(name.starts_with("Capture example.com "), "{name}");
        assert!(name.contains(" at "), "{name}");
        assert!(capture_file_name("data:text/html,x", 0).starts_with("Capture Page "));
    }

    #[test]
    fn two_saves_with_one_name_both_get_a_file() {
        let folder =
            std::env::temp_dir().join(format!("ardia-capture-save-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let first = write_unique(&folder, "Capture a/b at 1:2", &[1]).unwrap();
        let second = write_unique(&folder, "Capture a/b at 1:2", &[2]).unwrap();
        assert_eq!(first.file_name().unwrap(), "Capture a-b at 1.2.png");
        assert_eq!(second.file_name().unwrap(), "Capture a-b at 1.2 2.png");
        assert_eq!(std::fs::read(&second).unwrap(), vec![2]);
        let _ = std::fs::remove_dir_all(&folder);
    }
}
