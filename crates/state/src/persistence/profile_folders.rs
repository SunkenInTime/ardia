use super::DataDir;
use crate::downloads::saved_profile_folder;
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub(super) struct ProfileFolders {
    root: PathBuf,
    name_on_disk: fn(&str) -> String,
}

impl DataDir {
    pub fn with_profile_folders(mut self, root: PathBuf, name_on_disk: fn(&str) -> String) -> Self {
        self.profile_folders = Some(ProfileFolders { root, name_on_disk });
        self
    }

    pub(crate) fn profile_folder(&self, data: &str) -> Option<PathBuf> {
        let folders = self.profile_folders.as_ref()?;
        let folder = saved_profile_folder(data)?;
        Some(folders.root.join((folders.name_on_disk)(&folder)))
    }
}
