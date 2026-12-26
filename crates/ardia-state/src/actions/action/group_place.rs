use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupPlace {
    pub before: Option<TabId>,
    pub pinned: bool,
    pub parent: Option<GroupId>,
}
