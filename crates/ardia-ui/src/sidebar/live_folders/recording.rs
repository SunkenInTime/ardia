use std::cell::Cell;
use std::sync::{Arc, Weak};
use std::time::Instant;

use ardia_state::ProfileId;
use gpui::{App, IntoElement, RenderOnce, SharedString, Window};

use super::LiveFeed;
use super::rows::{Folder, FolderData, updating};
use crate::sidebar::clear_divider::pinned_collapsed;
use crate::sidebar::completed_footer::{SHOWN_FOR, is_open};
use crate::sidebar::group_list::GroupBlock;
use crate::sidebar::group_list::folder_art::FOLDER_OPEN;
use crate::sidebar::group_list::motion::{fold_in_motion, group_ui, unhover_on_mount, with_folds};
use crate::sidebar::group_list::panel::now_millis;
use crate::sidebar::motion_clock;
use crate::window::chrome::Chrome;

#[derive(Clone, Copy, Debug, Default)]
pub(in crate::sidebar) struct Drawn {
    pub(in crate::sidebar) moving: bool,
    pub(in crate::sidebar) hovered: bool,
}

thread_local! {
    static DRAWN: Cell<Drawn> = const { Cell::new(Drawn { moving: false, hovered: false }) };
}

pub(super) fn note_drawn(moving: bool, hovered: bool) {
    let seen = DRAWN.get();
    DRAWN.set(Drawn {
        moving: seen.moving || moving,
        hovered: seen.hovered || hovered,
    });
}

pub(in crate::sidebar) fn take_drawn() -> Drawn {
    DRAWN.take()
}

pub(in crate::sidebar) fn folding(window: &Window, cx: &mut App) -> bool {
    with_folds(window, cx, |_| fold_in_motion())
}

#[derive(IntoElement)]
pub(super) struct FolderBlock {
    pub(super) slot: String,
    pub(super) block: GroupBlock,
}

impl RenderOnce for FolderBlock {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let block = self.block;
        unhover_on_mount(&block.id, window, cx);
        let lid = window.use_keyed_state(
            SharedString::from(format!("live-lid:{}", block.id)),
            cx,
            |_, _| (block.collapsed, None::<Instant>),
        );
        let turning = lid.update(cx, |(collapsed, turned), _| {
            if *collapsed != block.collapsed {
                *collapsed = block.collapsed;
                *turned = Some(motion_clock::now());
            }
            turned.is_some_and(|at| motion_clock::since(at) < FOLDER_OPEN)
        });
        let kept: Vec<bool> = block.members.iter().map(|member| member.kept).collect();
        let ui = group_ui(window, cx);
        let hovered = ui.innermost(&block.id);
        let (_, fading) = ui.box_opacity(&block.id, hovered || block.at_rest);
        let leaving = ui.leaving_rows(&block.id, block.collapsed, &kept).is_some();
        note_drawn(turning || fading || leaving, hovered);
        if hovered {
            crate::sidebar::page_snapshots::drop_slot(&self.slot);
        }
        block
    }
}

pub(super) fn folders<'a>(c: &Chrome<'a>) -> &'a [(Folder, FolderData)] {
    c.ui.live_feed.as_ref().map_or(&[], |feed| &feed.folders)
}

pub fn has_folders(c: &Chrome, profile: &ProfileId) -> bool {
    folders(c).iter().any(|(f, _)| &f.profile_id == profile)
}

fn completed_shown(data: &FolderData) -> usize {
    let now = now_millis();
    data.completed
        .iter()
        .filter(|row| now - row.at < SHOWN_FOR)
        .count()
}

#[derive(Clone, Debug, Default)]
pub(in crate::sidebar) struct PinnedMark {
    feed: Weak<LiveFeed>,
    completed: usize,
    collapsed: bool,
}

impl PartialEq for PinnedMark {
    fn eq(&self, other: &Self) -> bool {
        self.completed == other.completed
            && self.collapsed == other.collapsed
            && self.feed.ptr_eq(&other.feed)
    }
}

impl Eq for PinnedMark {}

impl PinnedMark {
    pub(in crate::sidebar) fn now(c: &Chrome, profile: &ProfileId) -> Self {
        Self {
            feed: c
                .ui
                .live_feed
                .as_ref()
                .filter(|_| has_folders(c, profile))
                .map(Arc::downgrade)
                .unwrap_or_default(),
            completed: folders(c)
                .iter()
                .filter(|(folder, _)| &folder.profile_id == profile)
                .map(|(_, data)| completed_shown(data))
                .sum(),
            collapsed: pinned_collapsed(c, profile),
        }
    }
}

fn plays(folder: &Folder, data: &FolderData, completed_open: bool) -> bool {
    updating(data.status.as_ref())
        || (data.status.is_none() && data.items.is_empty())
        || !data.completing.is_empty()
        || (completed_open && !folder.collapsed && completed_shown(data) > 0)
}

pub(in crate::sidebar) fn requires_live_render(c: &Chrome, profile: &ProfileId) -> bool {
    let now = motion_clock::now();
    folders(c)
        .iter()
        .filter(|(folder, _)| &folder.profile_id == profile)
        .any(|(folder, data)| {
            fold_in_motion()
                || plays(
                    folder,
                    data,
                    is_open(&format!("{}:{}", c.window.id, folder.id), now),
                )
        })
}

#[cfg(test)]
mod tests {
    use super::super::rows::fixtures::{folder, pr};
    use super::super::rows::{Completion, FetchState, FolderKind, Section, Status};
    use super::*;

    #[test]
    fn only_a_folder_that_plays_needs_a_live_render() {
        let mut states = vec![None];
        for state in [
            FetchState::Initializing,
            FetchState::Idle,
            FetchState::Updating,
            FetchState::Error,
        ] {
            states.push(Some(Status {
                state,
                last_fetch: None,
                error: None,
            }));
        }
        for status in states {
            for bits in 0u8..32 {
                let [completing, completed, open, collapsed, listed] =
                    [1, 2, 4, 8, 16].map(|b| bits & b != 0);
                let mut f = folder(FolderKind::PullRequests);
                f.collapsed = collapsed;
                let mut data = FolderData {
                    status,
                    ..FolderData::default()
                };
                if listed {
                    data.items.push(pr("3", Section::Review, None));
                }
                if completing {
                    data.completing.insert("1".into(), Completion::Merged);
                }
                if completed {
                    data.completed
                        .push(crate::sidebar::completed_footer::CompletedRow {
                            item: "2".into(),
                            title: "Done".into(),
                            state: Completion::Merged,
                            at: now_millis(),
                        });
                }
                let spins = status.map_or(!listed, |status| {
                    matches!(
                        status.state,
                        FetchState::Initializing | FetchState::Updating
                    )
                });
                assert_eq!(
                    plays(&f, &data, open),
                    spins || completing || (completed && open && !collapsed),
                    "{status:?} {bits:05b}"
                );
            }
        }
    }
}
