use super::*;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NewTab {
    pub url: Option<String>,
    pub profile: Option<ProfileId>,
    pub opener: Option<TabId>,
    pub background: bool,
    pub index: Option<usize>,
    pub after: Option<TabId>,
    pub pin: Option<TabPin>,
    pub group: Option<GroupId>,
    pub pinned_url: Option<String>,
    pub snapshot: Option<Box<TabSnapshot>>,
    pub require_profile: Option<ProfileId>,
    pub opens_split: bool,
    pub container: Option<ContainerId>,
    pub by_page: bool,
    pub source: NewTabSource,
}
