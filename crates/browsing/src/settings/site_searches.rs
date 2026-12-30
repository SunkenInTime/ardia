use omnibox::site_search::{CustomSiteSearch, custom_site_searches_from, readable_site_searches};
use serde_json::value::{RawValue, to_raw_value};

use super::{LONGEST_SITE_SEARCHES, SettingError};

pub struct StoredSiteSearches {
    entries: Vec<Box<RawValue>>,
    visible: Vec<(usize, CustomSiteSearch)>,
}

impl StoredSiteSearches {
    pub fn read(raw: &str) -> Result<Self, SettingError> {
        if raw.len() > LONGEST_SITE_SEARCHES {
            return Err(SettingError::InvalidValue);
        }
        let entries: Vec<Box<RawValue>> = match serde_json::from_str(raw) {
            Ok(list) => list,
            Err(_) => vec![to_raw_value(raw).map_err(|_| SettingError::InvalidValue)?],
        };
        let parsed = entries
            .iter()
            .map(|entry| serde_json::from_str::<CustomSiteSearch>(entry.get()).ok());
        let visible = readable_site_searches(parsed).collect();
        Ok(Self { entries, visible })
    }

    #[must_use]
    pub fn sites(&self) -> Vec<CustomSiteSearch> {
        self.visible.iter().map(|(_, site)| site.clone()).collect()
    }

    pub fn saving(self, sites: &[CustomSiteSearch]) -> Result<String, SettingError> {
        if custom_site_searches_from(sites) != sites {
            return Err(SettingError::InvalidValue);
        }
        let mut wanted: Vec<_> = sites.iter().enumerate().collect();
        let mut visible = self.visible.into_iter().peekable();
        let mut kept = Vec::with_capacity(self.entries.len() + sites.len());
        for (index, stored) in self.entries.into_iter().enumerate() {
            let Some((_, before)) = visible.next_if(|(at, _)| *at == index) else {
                kept.push((usize::MAX, stored));
                continue;
            };
            let Some(at) = wanted.iter().position(|(_, site)| site.id == before.id) else {
                continue;
            };
            let (order, site) = wanted.remove(at);
            let entry = if *site == before {
                stored
            } else {
                written(site)?
            };
            kept.push((order, entry));
        }
        for (order, site) in wanted {
            kept.push((order, written(site)?));
        }
        let in_place = listed(&kept)?;
        let shown = Self::read(&in_place)?.sites();
        let mut shown = shown.iter();
        if sites.iter().all(|site| shown.any(|other| other == site)) {
            return Ok(in_place);
        }
        kept.sort_by_key(|(order, _)| *order);
        let reordered = listed(&kept)?;
        if !Self::read(&reordered)?.sites().starts_with(sites) {
            return Err(SettingError::InvalidValue);
        }
        Ok(reordered)
    }
}

fn written(site: &CustomSiteSearch) -> Result<Box<RawValue>, SettingError> {
    to_raw_value(site).map_err(|_| SettingError::InvalidValue)
}

fn listed(kept: &[(usize, Box<RawValue>)]) -> Result<String, SettingError> {
    let entries: Vec<&RawValue> = kept.iter().map(|(_, entry)| entry.as_ref()).collect();
    serde_json::to_string(&entries).map_err(|_| SettingError::InvalidValue)
}
