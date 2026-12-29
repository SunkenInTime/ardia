use std::sync::Arc;

use serde_json::{Map, Value};

use super::Tx;
use super::changes::Topics;
use crate::groups::{FOLDER_LOOKS, FolderLook, GroupColor};
use crate::ids::BookmarkId;
use crate::state::BrowserState;

impl BrowserState {
    fn folder_look_rows(&self) -> Option<&Map<String, Value>> {
        self.persisted.extra.get(FOLDER_LOOKS)?.as_object()
    }

    pub fn folder_look(&self, folder: &BookmarkId) -> Option<FolderLook> {
        let row = self.folder_look_rows()?.get(folder.as_str())?.as_object()?;
        FolderLook::new(
            row.get("icon").and_then(Value::as_str).map(str::to_owned),
            row.get("color")
                .and_then(Value::as_str)
                .and_then(GroupColor::from_key),
        )
    }

    pub fn folder_looks_of<'a>(
        &self,
        folders: impl IntoIterator<Item = &'a BookmarkId>,
    ) -> Vec<(BookmarkId, FolderLook)> {
        folders
            .into_iter()
            .filter_map(|folder| Some((folder.clone(), self.folder_look(folder)?)))
            .collect()
    }

    pub fn orphaned_folder_looks(&self, engine: &str) -> Vec<BookmarkId> {
        let tree = self.bookmarks.get(engine);
        self.folder_look_rows()
            .into_iter()
            .flatten()
            .filter(|(_, row)| row.get("engine").and_then(Value::as_str) == Some(engine))
            .filter(|(folder, _)| tree.is_none_or(|t| t.get(folder).is_none()))
            .map(|(folder, _)| BookmarkId::new(folder))
            .collect()
    }

    fn engine_holding(&self, folder: &BookmarkId) -> Option<&str> {
        self.bookmarks
            .iter()
            .find(|(_, tree)| tree.get(folder.as_str()).is_some())
            .map(|(engine, _)| engine.as_str())
    }
}

impl Tx<'_> {
    pub(super) fn remember_folder_looks(&mut self, looks: Vec<(BookmarkId, FolderLook)>) {
        let looks: Vec<_> = looks
            .into_iter()
            .filter_map(|(folder, look)| {
                let engine = self.s.engine_holding(&folder)?.to_owned();
                Some((folder, look, engine))
            })
            .collect();
        if looks.is_empty() {
            return;
        }
        let extra = &mut Arc::make_mut(&mut self.s.persisted).extra;
        let table = extra
            .entry(FOLDER_LOOKS.to_owned())
            .or_insert_with(|| Value::Object(Map::new()));
        if !table.is_object() {
            *table = Value::Object(Map::new());
        }
        let Some(table) = table.as_object_mut() else {
            return;
        };
        for (folder, look, engine) in looks {
            let mut row = Map::new();
            row.insert("icon".into(), look.icon.map_or(Value::Null, Value::String));
            row.insert(
                "color".into(),
                look.color
                    .map_or(Value::Null, |color| Value::from(color.key())),
            );
            row.insert("engine".into(), Value::String(engine));
            table.insert(folder.as_str().to_owned(), Value::Object(row));
        }
        self.out.changes.note(Topics::BOOKKEEPING, false);
    }

    pub(super) fn forget_folder_looks(&mut self, engine: &str, folders: &[BookmarkId]) {
        let tree = self.s.bookmarks.get(engine);
        let Some(Value::Object(table)) = self.s.persisted.extra.get(FOLDER_LOOKS) else {
            return;
        };
        let doomed: Vec<String> = folders
            .iter()
            .filter(|folder| tree.is_none_or(|t| t.get(folder.as_str()).is_none()))
            .filter(|folder| {
                table
                    .get(folder.as_str())
                    .and_then(|row| row.get("engine"))
                    .and_then(Value::as_str)
                    == Some(engine)
            })
            .map(|folder| folder.as_str().to_owned())
            .collect();
        if doomed.is_empty() {
            return;
        }
        let extra = &mut Arc::make_mut(&mut self.s.persisted).extra;
        if let Some(Value::Object(table)) = extra.get_mut(FOLDER_LOOKS) {
            for folder in &doomed {
                table.remove(folder);
            }
        }
        self.out.changes.note(Topics::BOOKKEEPING, false);
    }
}
