use std::path::Path;

pub(super) fn normalized_dedup_key(path: &Path) -> String {
    path.to_string_lossy().trim_end_matches('/').to_owned()
}
