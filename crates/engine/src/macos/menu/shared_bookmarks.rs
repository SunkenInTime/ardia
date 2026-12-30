use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::ops::Deref;
use std::sync::Arc;

use super::MenuBookmark;

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct MenuBookmarks {
    pub recent: Vec<MenuBookmark>,
    pub bar: Vec<MenuBookmark>,
    pub other: Vec<MenuBookmark>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharedBookmarks {
    rows: Arc<MenuBookmarks>,
    hash: u64,
}

impl SharedBookmarks {
    pub fn same_rows(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.rows, &other.rows)
    }
}

impl From<MenuBookmarks> for SharedBookmarks {
    fn from(rows: MenuBookmarks) -> Self {
        let mut hasher = DefaultHasher::new();
        rows.hash(&mut hasher);
        SharedBookmarks {
            hash: hasher.finish(),
            rows: Arc::new(rows),
        }
    }
}

impl Default for SharedBookmarks {
    fn default() -> Self {
        MenuBookmarks::default().into()
    }
}

impl Deref for SharedBookmarks {
    type Target = MenuBookmarks;

    fn deref(&self) -> &MenuBookmarks {
        &self.rows
    }
}

impl Hash for SharedBookmarks {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.hash.hash(state);
    }
}
