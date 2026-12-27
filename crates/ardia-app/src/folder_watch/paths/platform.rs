use std::path::Path;

pub(super) fn keeps_its_separator(path: &Path) -> bool {
    cfg!(windows) && path.has_root() && path.parent().is_none()
}

pub(super) fn can_be_watched(path: &Path) -> bool {
    !ardia_platform::OsKind::current().is_mac() || path.to_str().is_some()
}

#[cfg(any(test, windows))]
impl super::Root {
    pub(in super::super) fn matches_missing_child_case_insensitive(&self, path: &Path) -> bool {
        if self.real == self.stream || path.parent() != Some(self.stream.as_path()) {
            return false;
        }
        let Ok(rest) = self.real.strip_prefix(&self.stream) else {
            return false;
        };
        let Some(std::path::Component::Normal(expected)) = rest.components().next() else {
            return true;
        };
        let Some(actual) = path.file_name() else {
            return false;
        };
        match (actual.to_str(), expected.to_str()) {
            (Some(a), Some(b)) => a.eq_ignore_ascii_case(b) || a.to_lowercase() == b.to_lowercase(),
            _ => true,
        }
    }
}
