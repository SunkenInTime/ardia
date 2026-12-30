use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Serialize;

use super::installed::{ItemEnabled, places_in};
use super::{Menu, MenuBar, MenuItem};

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

thread_local! {
    static INSTALLED: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

#[derive(Debug)]
struct Held {
    id: u64,
    menu: Menu,
    places: Vec<ItemEnabled>,
}

#[derive(Clone, Debug)]
pub struct HeldMenu(Arc<Held>);

impl HeldMenu {
    pub fn new(menu: Menu) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let places = places_in(&menu)
            .into_iter()
            .map(|place| ItemEnabled {
                menu: Vec::new(),
                held: Some(id),
                ..place
            })
            .collect();
        Self(Arc::new(Held { id, menu, places }))
    }

    pub fn id(&self) -> u64 {
        self.0.id
    }

    pub fn menu(&self) -> &Menu {
        &self.0.menu
    }

    pub(super) fn places(&self) -> &[ItemEnabled] {
        &self.0.places
    }
}

impl PartialEq for HeldMenu {
    fn eq(&self, other: &Self) -> bool {
        self.id() == other.id()
    }
}

impl Eq for HeldMenu {}

impl Serialize for HeldMenu {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Spec {
            id: u64,
        }
        Spec { id: self.id() }.serialize(serializer)
    }
}

#[derive(Serialize)]
struct HeldSpec<'a> {
    id: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    menu: Option<&'a Menu>,
}

#[derive(Serialize)]
pub struct InstallSpec<'a> {
    menus: &'a [Menu],
    held: Vec<HeldSpec<'a>>,
}

impl MenuBar {
    pub fn held(&self) -> impl Iterator<Item = &HeldMenu> {
        self.menus
            .iter()
            .flat_map(|menu| &menu.items)
            .filter_map(|item| match item {
                MenuItem::Held(held) => Some(held),
                _ => None,
            })
    }

    pub fn install_spec(&self, installed: &[u64]) -> InstallSpec<'_> {
        InstallSpec {
            menus: &self.menus,
            held: self
                .held()
                .map(|held| HeldSpec {
                    id: held.id(),
                    menu: (!installed.contains(&held.id())).then(|| held.menu()),
                })
                .collect(),
        }
    }

    pub(super) fn install_once(
        &self,
        send: impl FnOnce(&InstallSpec) -> crate::error::EngineResult<()>,
    ) -> crate::error::EngineResult<()> {
        let installed = INSTALLED.take();
        send(&self.install_spec(&installed))?;
        INSTALLED.set(self.held().map(HeldMenu::id).collect());
        Ok(())
    }
}
