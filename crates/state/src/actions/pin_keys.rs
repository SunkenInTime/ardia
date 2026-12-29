use super::*;

mod key_owners;

pub(super) struct ByPinKey<'a>(HashMap<&'a str, Vec<&'a Arc<Tab>>>);

impl<'a> ByPinKey<'a> {
    pub(super) fn of(tabs: &'a [Arc<Tab>]) -> Self {
        let mut keys: HashMap<&str, Vec<&Arc<Tab>>> = HashMap::new();
        for tab in tabs {
            keys.entry(tab.pin_key()).or_default().push(tab);
        }
        ByPinKey(keys)
    }

    pub(super) fn unused(&self, key: &str, used: &HashSet<TabId>) -> Vec<&'a Arc<Tab>> {
        let mut same = self.0.get(key).cloned().unwrap_or_default();
        same.retain(|tab| !used.contains(&tab.id));
        same
    }
}
