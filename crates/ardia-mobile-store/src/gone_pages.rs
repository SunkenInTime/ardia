use std::collections::{HashMap, HashSet};

use ardia_omnibox::suggest::{document_key, page_key};
use rusqlite::{Connection, Params, Transaction};

use crate::error::StoreResult;

type Space = Option<String>;

const VISITS_TO_DOCUMENT: &str = "SELECT DISTINCT url, space_id FROM visits \
     WHERE url IN (?1, ?1 || '/') \
     OR (url >= ?1 || '#' AND url < ?1 || '$') \
     OR (url >= ?1 || '/#' AND url < ?1 || '/$')";

fn document_of(page: &str) -> &str {
    page.split_once('#').map_or(page, |(document, _)| document)
}

fn visits_left(
    conn: &Connection,
    sql: &str,
    values: impl Params,
) -> StoreResult<Vec<(String, Space)>> {
    let mut statement = conn.prepare_cached(sql)?;
    let mut rows = statement.query(values)?;
    let mut visits = Vec::new();
    while let Some(row) = rows.next()? {
        visits.push((page_key(&row.get::<_, String>(0)?), row.get(1)?));
    }
    Ok(visits)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GonePages {
    everything: bool,
    everywhere: HashSet<String>,
    by_space: HashMap<Space, HashSet<String>>,
    visited: HashMap<Space, HashSet<String>>,
}

impl GonePages {
    pub(crate) fn everything() -> Self {
        Self {
            everything: true,
            ..Self::default()
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    #[must_use]
    pub fn covers(&self, url: &str, space: Option<&str>) -> bool {
        self.covers_page(&page_key(url), space)
    }

    fn covers_page(&self, page: &str, space: Option<&str>) -> bool {
        let is_in = |spaces: &HashMap<Space, HashSet<String>>| {
            spaces
                .iter()
                .any(|(of, pages)| of.as_deref() == space && pages.contains(page))
        };
        let is_gone = self.everything || self.everywhere.contains(page) || is_in(&self.by_space);
        is_gone && !is_in(&self.visited)
    }

    pub(crate) fn keep_visited(&mut self, conn: &Connection) -> StoreResult<()> {
        let visits = if self.everything {
            visits_left(conn, "SELECT DISTINCT url, space_id FROM visits", [])?
        } else {
            let pages = self
                .everywhere
                .iter()
                .chain(self.by_space.values().flatten());
            let documents: HashSet<&str> = pages.map(|page| document_of(page)).collect();
            let mut visits = Vec::new();
            for document in documents {
                visits.extend(visits_left(conn, VISITS_TO_DOCUMENT, [document])?);
            }
            visits
        };
        for (page, space) in visits {
            if let Some(pages) = self.by_space.get_mut(&space) {
                pages.remove(&page);
            }
            if self.covers_page(&page, space.as_deref()) {
                self.visited.entry(space).or_default().insert(page);
            }
        }
        self.by_space.retain(|_, pages| !pages.is_empty());
        Ok(())
    }

    pub(crate) fn unchecked(self) -> Self {
        Self {
            visited: HashMap::new(),
            ..self
        }
    }

    pub(crate) fn add(&mut self, more: Self) {
        if more.everything {
            *self = more;
            return;
        }
        if self.everything {
            return;
        }
        self.everywhere.extend(more.everywhere);
        for (space, pages) in more.by_space {
            self.by_space.entry(space).or_default().extend(pages);
        }
    }
}

#[derive(Default)]
pub(crate) struct Deleted {
    documents: HashMap<String, HashMap<String, HashSet<Space>>>,
}

impl Deleted {
    fn spaces_of(&mut self, url: &str) -> &mut HashSet<Space> {
        self.documents
            .entry(document_key(url).to_owned())
            .or_default()
            .entry(page_key(url))
            .or_default()
    }

    pub(crate) fn asked(&mut self, url: &str, spaces: impl IntoIterator<Item = Space>) {
        self.spaces_of(url).extend(spaces);
    }

    pub(crate) fn delete(
        &mut self,
        tx: &Transaction<'_>,
        filter: &str,
        values: impl Params,
    ) -> StoreResult<u64> {
        let mut statement = tx.prepare_cached(&format!(
            "DELETE FROM visits WHERE {filter} RETURNING url, space_id"
        ))?;
        let mut rows = statement.query(values)?;
        let mut removed = 0u64;
        while let Some(row) = rows.next()? {
            self.spaces_of(&row.get::<_, String>(0)?)
                .insert(row.get(1)?);
            removed = removed.saturating_add(1);
        }
        Ok(removed)
    }

    pub(crate) fn without_visits_left(self, tx: &Transaction<'_>) -> StoreResult<GonePages> {
        let mut gone = GonePages::default();
        for (document, pages) in self.documents {
            let mut left: HashMap<String, HashSet<Space>> = HashMap::new();
            for (page, space) in visits_left(tx, VISITS_TO_DOCUMENT, [document])? {
                left.entry(page).or_default().insert(space);
            }
            for (page, spaces) in pages {
                let Some(left) = left.get(&page) else {
                    gone.everywhere.insert(page);
                    continue;
                };
                for space in spaces.difference(left) {
                    gone.by_space
                        .entry(space.clone())
                        .or_default()
                        .insert(page.clone());
                }
            }
        }
        Ok(gone)
    }
}

#[cfg(test)]
#[path = "gone_pages_tests.rs"]
mod tests;
