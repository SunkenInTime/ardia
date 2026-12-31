use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use mobile_store::downloads::{DownloadCursor, DownloadRecord};
use mobile_store::history::{HistoryDays, VisitCursor};
use mobile_store::outbox::{self, OutboxAction};
use mobile_store::{SettingKey, SettingValue, Store, Tab, TabSpaces, now_ms};
use mobile_sync::companion::view::View;
use parking_lot::Mutex;

use crate::core::{Bookmarks, Downloads, History, Inner, MOST_PAGE, OutboxReport, Tabs};
use crate::error::{CoreError, CoreResult, InvalidReason};
use crate::events::{CoreEvent, EventHub};
use crate::logging::{LogLevel, log};

const MOST_CLOSED: u32 = 100;
const WIDEST_OFFSET_SECONDS: i32 = 18 * 3600;

#[derive(Debug, Clone, PartialEq, Eq)]
struct SpaceName {
    id: String,
    name: String,
    color: Option<String>,
    icon: Option<String>,
    is_default: bool,
}

#[derive(Default)]
pub(crate) struct SpaceBook {
    names: Mutex<Vec<SpaceName>>,
    revision: AtomicU64,
}

impl SpaceBook {
    pub(crate) fn learn(&self, view: &View, store: &Store, hub: &EventHub) {
        let names: Vec<SpaceName> = view
            .profiles
            .iter()
            .map(|p| SpaceName {
                id: p.sync_id.clone(),
                name: p.name.clone(),
                color: p.color.clone(),
                icon: p.icon.clone(),
                is_default: p.is_default,
            })
            .collect();
        let default_id = names.iter().find(|n| n.is_default).or(names.first());
        let default_id = default_id.map(|n| n.id.clone());
        let known = names.iter().map(|n| n.id.clone()).collect();
        let changed = {
            let mut current = self.names.lock();
            let changed = *current != names;
            *current = names;
            changed
        };
        if changed {
            let _ = store.learn_spaces(default_id, known);
            self.revision.fetch_add(1, Ordering::AcqRel);
            hub.send(CoreEvent::SpacesChanged);
        }
    }

    fn list(&self, spaces: &TabSpaces, open: &[Tab]) -> Vec<Space> {
        let names = self.names.lock().clone();
        let mut ids: Vec<(String, Option<SpaceName>)> = names
            .into_iter()
            .map(|name| (name.id.clone(), Some(name)))
            .collect();
        for id in spaces.known.iter().chain(spaces.default_id.iter()) {
            if !ids.iter().any(|(known, _)| known == id) {
                ids.push((id.clone(), None));
            }
        }
        let mut counts = vec![0_usize; ids.len()];
        for space in open
            .iter()
            .filter_map(|t| spaces.space_of(t.space_id.as_ref()))
        {
            for ((id, _), count) in ids.iter().zip(counts.iter_mut()) {
                if id == space {
                    *count += 1;
                }
            }
        }
        ids.into_iter()
            .zip(counts)
            .map(|((id, name), open_tabs)| Space {
                is_current: spaces.current.as_ref() == Some(&id),
                is_default: name
                    .as_ref()
                    .map_or_else(|| spaces.default_id.as_ref() == Some(&id), |n| n.is_default),
                name: name.as_ref().map_or_else(String::new, |n| n.name.clone()),
                color: name.as_ref().and_then(|n| n.color.clone()),
                icon: name.and_then(|n| n.icon),
                open_tabs: u32::try_from(open_tabs).unwrap_or(u32::MAX),
                id,
            })
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Space {
    pub id: String,
    pub name: String,
    pub color: Option<String>,
    pub icon: Option<String>,
    pub is_default: bool,
    pub is_current: bool,
    pub open_tabs: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BookmarkAdded {
    pub item_id: String,
    pub report: Option<OutboxReport>,
}

#[uniffi::export]
impl Tabs {
    #[must_use]
    pub fn spaces(&self) -> Vec<Space> {
        self.inner
            .store
            .with_tabs(|data| self.inner.spaces.list(&data.spaces, &data.open))
    }

    #[must_use]
    pub fn spaces_revision(&self) -> u64 {
        self.inner.spaces.revision.load(Ordering::Acquire)
    }

    #[must_use]
    pub fn recently_closed(&self, limit: u32) -> Vec<Tab> {
        self.inner.store.recently_closed(limit.min(MOST_CLOSED))
    }
}

#[uniffi::export]
impl History {
    pub async fn days(
        &self,
        before: Option<VisitCursor>,
        query: String,
        limit: u32,
        utc_offset_seconds: i32,
    ) -> CoreResult<HistoryDays> {
        if utc_offset_seconds.abs() > WIDEST_OFFSET_SECONDS {
            return Err(CoreError::invalid("utc offset", InvalidReason::Malformed));
        }
        let store = Arc::clone(&self.inner.store);
        let offset_ms = i64::from(utc_offset_seconds).saturating_mul(1000);
        self.inner
            .worker
            .run(move || Ok(store.history_days(before, &query, limit.min(MOST_PAGE), offset_ms)?))
            .await
    }

    pub async fn apply_legacy_removal(
        &self,
        urls: Vec<String>,
        profile_sync_id: Option<String>,
        includes_unassigned: bool,
        receipt: String,
    ) -> CoreResult<u64> {
        let store = Arc::clone(&self.inner.store);
        self.inner
            .worker
            .run(move || {
                Ok(store.apply_legacy_removal(
                    urls,
                    profile_sync_id,
                    includes_unassigned,
                    &receipt,
                )?)
            })
            .await
    }

    pub async fn delete_visits(&self, ids: Vec<i64>) -> CoreResult<u64> {
        let store = Arc::clone(&self.inner.store);
        self.inner
            .worker
            .run(move || Ok(store.delete_visits(ids)?))
            .await
    }

    pub async fn delete_site(&self, url: String) -> CoreResult<u64> {
        let store = Arc::clone(&self.inner.store);
        self.inner
            .worker
            .run(move || Ok(store.delete_history_site(url)?))
            .await
    }

    pub async fn take_gone_pages(&self) -> CoreResult<Option<Arc<GonePages>>> {
        let store = Arc::clone(&self.inner.store);
        let answer = self
            .inner
            .worker
            .run(move || GoneAnswer::take(store))
            .await?;
        let pages = answer.received();
        Ok((!pages.is_empty()).then(|| Arc::new(GonePages { pages })))
    }
}

pub(crate) struct GoneAnswer {
    store: Arc<Store>,
    pages: mobile_store::gone_pages::GonePages,
}

impl GoneAnswer {
    pub(crate) fn take(store: Arc<Store>) -> CoreResult<Self> {
        let pages = store.take_gone_pages()?;
        Ok(Self { store, pages })
    }

    pub(crate) fn received(mut self) -> mobile_store::gone_pages::GonePages {
        std::mem::take(&mut self.pages)
    }
}

impl Drop for GoneAnswer {
    fn drop(&mut self) {
        self.store
            .return_gone_pages(std::mem::take(&mut self.pages));
    }
}

#[derive(uniffi::Object)]
pub struct GonePages {
    pages: mobile_store::gone_pages::GonePages,
}

#[uniffi::export]
impl GonePages {
    #[must_use]
    pub fn covers(&self, url: &str, space_id: Option<String>) -> bool {
        self.pages.covers(url, space_id.as_deref())
    }
}

#[uniffi::export]
impl Bookmarks {
    pub async fn add(
        &self,
        url: String,
        title: String,
        space_id: Option<String>,
    ) -> CoreResult<BookmarkAdded> {
        let Some(group) = self.inner.desk.group().map(std::path::Path::to_path_buf) else {
            return Err(CoreError::invalid(
                "app group dir",
                InvalidReason::NotAllowed,
            ));
        };
        let desk = self.inner.desk.clone();
        self.inner
            .worker
            .run(move || {
                let now = now_ms();
                let item_id = outbox::enqueue(
                    &group,
                    OutboxAction::SaveBookmark {
                        url,
                        title,
                        space_id,
                    },
                    now,
                )?;
                let report = desk.ingest(now).ok();
                if report.is_none() {
                    log(LogLevel::Warn, "bookmarks.add_deferred", None);
                }
                Ok(BookmarkAdded { item_id, report })
            })
            .await
    }
}

#[uniffi::export]
impl Downloads {
    pub async fn page(
        &self,
        before: Option<DownloadCursor>,
        limit: u32,
    ) -> CoreResult<Vec<DownloadRecord>> {
        let store = Arc::clone(&self.inner.store);
        self.inner
            .worker
            .run(move || Ok(store.downloads_page(before.as_ref(), limit.min(MOST_PAGE))?))
            .await
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SettingEntry {
    pub key: SettingKey,
    pub name: String,
    pub value: SettingValue,
    pub is_explicit: bool,
}

#[derive(uniffi::Object)]
pub struct Settings {
    pub(crate) inner: Arc<Inner>,
}

#[uniffi::export]
impl Settings {
    #[must_use]
    pub fn get(&self, key: SettingKey) -> SettingValue {
        self.inner.store.setting(key)
    }

    pub fn set(&self, key: SettingKey, value: SettingValue) -> CoreResult<()> {
        let clears_on_exit = match (key, &value) {
            (SettingKey::ClearDataOnExit, SettingValue::Bool(on)) => Some(*on),
            (SettingKey::ClearDataOnExit, _) => Some(false),
            _ => None,
        };
        if key == SettingKey::SearchEngine {
            self.inner.store.choose_search_engine(&value)?;
        } else {
            self.inner.store.set_setting(key, &value)?;
        }
        if let Some(on) = clears_on_exit {
            self.inner.exit_clear.lock().switched();
            self.inner.mark_uncleared(on)?;
        }
        Ok(())
    }

    pub fn persist_waiting(&self) -> CoreResult<()> {
        Ok(self.inner.store.database().persist()?)
    }

    #[must_use]
    pub fn all(&self) -> Vec<SettingEntry> {
        self.inner
            .store
            .all_settings()
            .into_iter()
            .map(|(key, value, is_explicit)| SettingEntry {
                key,
                name: key.key().to_owned(),
                value,
                is_explicit,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use mobile_store::TabOrigin;

    use super::*;

    fn scanned(book: &SpaceBook, spaces: &TabSpaces, open: &[Tab]) -> Vec<Space> {
        let names = book.names.lock().clone();
        let mut ids: Vec<(String, Option<SpaceName>)> = names
            .into_iter()
            .map(|name| (name.id.clone(), Some(name)))
            .collect();
        for id in spaces.known.iter().chain(spaces.default_id.iter()) {
            if !ids.iter().any(|(known, _)| known == id) {
                ids.push((id.clone(), None));
            }
        }
        ids.into_iter()
            .map(|(id, name)| Space {
                is_current: spaces.current.as_ref() == Some(&id),
                is_default: name
                    .as_ref()
                    .map_or_else(|| spaces.default_id.as_ref() == Some(&id), |n| n.is_default),
                name: name.as_ref().map_or_else(String::new, |n| n.name.clone()),
                color: name.as_ref().and_then(|n| n.color.clone()),
                icon: name.and_then(|n| n.icon),
                open_tabs: u32::try_from(
                    open.iter()
                        .filter(|t| spaces.space_of(t.space_id.as_ref()) == Some(&id))
                        .count(),
                )
                .unwrap_or(u32::MAX),
                id,
            })
            .collect()
    }

    struct Rng(u64);

    impl Rng {
        fn below(&mut self, bound: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            usize::try_from(self.0 % u64::try_from(bound).unwrap()).unwrap()
        }

        fn pick(&mut self, pool: &[&str]) -> Option<String> {
            let at = self.below(pool.len() + 1);
            pool.get(at).map(|id| (*id).to_owned())
        }
    }

    fn tab(n: usize, space_id: Option<String>) -> Tab {
        Tab {
            id: format!("T{n}"),
            url: format!("https://counted{n}.example/"),
            title: String::new(),
            created_ms: 0,
            last_active_ms: 0,
            archived_at_ms: None,
            position: f64::from(u32::try_from(n).unwrap()),
            space_id,
            favicon_url: None,
            theme_color: None,
            snapshot_file: None,
            origin: TabOrigin::Typed,
            received_key: None,
            received_from_device: None,
            pinned_key: None,
            is_private: false,
        }
    }

    #[test]
    fn one_pass_space_counts_match_a_scan_per_space() {
        let pool = ["home", "work", "side", "gone", "home"];
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        for round in 0..400 {
            let book = SpaceBook::default();
            *book.names.lock() = (0..rng.below(4))
                .filter_map(|n| {
                    rng.pick(&pool).map(|id| SpaceName {
                        name: format!("{id} {n}"),
                        color: (n % 2 == 0).then(|| "#123456".to_owned()),
                        icon: (n % 3 == 0).then(|| "star".to_owned()),
                        is_default: n == 0,
                        id,
                    })
                })
                .collect();
            let spaces = TabSpaces {
                current: rng.pick(&pool),
                default_id: rng.pick(&pool),
                known: (0..rng.below(5)).filter_map(|_| rng.pick(&pool)).collect(),
            };
            let open: Vec<Tab> = (0..rng.below(60))
                .map(|n| tab(n, rng.pick(&pool)))
                .collect();
            assert_eq!(
                book.list(&spaces, &open),
                scanned(&book, &spaces, &open),
                "round {round}"
            );
        }
    }
}
