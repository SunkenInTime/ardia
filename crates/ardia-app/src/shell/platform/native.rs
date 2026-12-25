use crate::shell::Shell;
use gpui::App;
#[derive(Clone, Debug, PartialEq)]
pub enum UpdateNotice {}

impl Shell {
    pub(crate) fn show_update_notice(
        &mut self,
        notice: UpdateNotice,
        _: crate::counted::Carried,
        _: &mut App,
    ) {
        match notice {}
    }
}
