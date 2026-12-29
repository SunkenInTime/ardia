use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use state::downloads::{Download, DownloadState, FileIdentity};

use gpui::{
    App, AppContext as _, Context, EntityId, ExternalPaths, FileDragPaths, Image, IntoElement,
    ParentElement as _, Render, StatefulInteractiveElement, Styled as _, StyledImage as _, Window,
    div,
};

use crate::scale::px;

pub const FILE_DRAG_ICON: f32 = 32.0;

enum FileCheck {
    Pending,
    Verified,
    Rejected,
}

struct Gesture {
    serial: u64,
    path: PathBuf,
    checked: FileCheck,
}

thread_local! {
    static GESTURE: RefCell<Option<Gesture>> = const { RefCell::new(None) };
    static REJECTED: RefCell<HashSet<PathBuf>> = RefCell::new(HashSet::new());
    static DRAG_SERIAL: Cell<u64> = const { Cell::new(0) };
}

pub struct FileDragGhost {
    icon: Option<Arc<Image>>,
}

impl Render for FileDragGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size(px(FILE_DRAG_ICON))
            .children(self.icon.clone().map(|icon| {
                gpui::img(icon)
                    .size(px(FILE_DRAG_ICON))
                    .object_fit(gpui::ObjectFit::Contain)
            }))
    }
}

pub struct PrivateFileDrag(pub PathBuf);

pub fn plain_path(path: &Path) -> bool {
    path.is_absolute()
        && !path
            .as_os_str()
            .to_string_lossy()
            .split(std::path::is_separator)
            .any(|segment| segment == "." || segment == "..")
}

fn symlinked_ancestor(path: &Path) -> bool {
    path.ancestors()
        .skip(1)
        .filter(|ancestor| !ancestor.as_os_str().is_empty())
        .any(|ancestor| {
            std::fs::symlink_metadata(ancestor).is_ok_and(|found| found.file_type().is_symlink())
        })
}

pub fn verified_file(path: &Path, recorded: Option<FileIdentity>) -> Option<FileIdentity> {
    if !plain_path(path) {
        return None;
    }
    let found = FileIdentity::of_regular_file_without_following(path.to_str()?)?;
    match recorded {
        Some(recorded) => recorded.same_file(&found).then_some(found),
        None => (!symlinked_ancestor(path)).then_some(found),
    }
}

pub fn draggable_download(download: &Download) -> bool {
    download.state == DownloadState::Finished
        && !download.path.is_empty()
        && plain_path(Path::new(&download.path))
}

pub fn dragged_file(path: &str) -> Option<ExternalPaths> {
    (!path.is_empty() && plain_path(Path::new(path)))
        .then(|| ExternalPaths(smallvec::smallvec![PathBuf::from(path)]))
}

pub fn rejected(path: &Path) -> bool {
    REJECTED.with(|rejected| rejected.borrow().contains(path))
}

pub fn forget_verdicts() {
    REJECTED.with(|rejected| rejected.borrow_mut().clear());
}

pub fn forget_verdict(path: &Path) {
    REJECTED.with(|rejected| rejected.borrow_mut().remove(path));
}

pub fn begin_check(path: &Path) -> u64 {
    let serial = DRAG_SERIAL.with(|serial| {
        serial.set(serial.get() + 1);
        serial.get()
    });
    GESTURE.with(|gesture| {
        *gesture.borrow_mut() = Some(Gesture {
            serial,
            path: path.to_path_buf(),
            checked: FileCheck::Pending,
        })
    });
    serial
}

pub fn finish_check(serial: u64, found: Option<FileIdentity>) -> bool {
    let rejected_path = GESTURE.with(|gesture| {
        let mut gesture = gesture.borrow_mut();
        let current = gesture
            .as_mut()
            .filter(|current| current.serial == serial)?;
        current.checked = if found.is_some() {
            FileCheck::Verified
        } else {
            FileCheck::Rejected
        };
        Some(matches!(current.checked, FileCheck::Rejected).then(|| current.path.clone()))
    });
    let Some(rejected_path) = rejected_path else {
        return false;
    };
    if let Some(path) = rejected_path {
        REJECTED.with(|rejected| rejected.borrow_mut().insert(path));
    }
    true
}

pub fn outbound(path: &Path) -> Option<FileDragPaths> {
    let verified = GESTURE.with(|gesture| {
        gesture.borrow().as_ref().is_some_and(|current| {
            current.path == path && matches!(current.checked, FileCheck::Verified)
        })
    });
    if !verified {
        return None;
    }
    telemetry::counts::count("download_files_dragged_out");
    Some(FileDragPaths::new([(path.to_path_buf(), false)]))
}

fn verify_as_the_drag_starts(
    path: PathBuf,
    recorded: Option<FileIdentity>,
    drag: EntityId,
    window: &mut Window,
    cx: &mut App,
) {
    let serial = begin_check(&path);
    window
        .spawn(cx, async move |cx| {
            let found = cx
                .background_executor()
                .spawn(async move { verified_file(&path, recorded) })
                .await;
            let _ = cx.update(|window, cx| {
                if cx.active_drag_view_id() != Some(drag) || !finish_check(serial, found) {
                    return;
                }
                if found.is_some() {
                    window.offer_active_drag_to_platform(cx);
                } else {
                    cx.stop_active_drag(window);
                }
                window.refresh();
            });
        })
        .detach();
}

fn arm<E: StatefulInteractiveElement, T: 'static>(
    element: E,
    value: T,
    path: PathBuf,
    recorded: Option<FileIdentity>,
    icon: Option<Arc<Image>>,
) -> E {
    if rejected(&path) {
        return element;
    }
    let checked = path.clone();
    element
        .on_drag(value, move |_, _, window, cx| {
            let icon = icon.clone();
            let ghost = cx.new(|_| FileDragGhost { icon });
            verify_as_the_drag_starts(checked.clone(), recorded, ghost.entity_id(), window, cx);
            ghost
        })
        .external_file_drag_payload::<T>(move |_, _, _| outbound(&path))
}

pub fn drags_file<E: StatefulInteractiveElement>(
    element: E,
    path: &str,
    recorded: Option<FileIdentity>,
    icon: Option<Arc<Image>>,
) -> E {
    let Some(file) = dragged_file(path) else {
        return element;
    };
    arm(element, file, PathBuf::from(path), recorded, icon)
}

pub fn drags_file_privately<E: StatefulInteractiveElement>(
    element: E,
    path: &str,
    recorded: Option<FileIdentity>,
    icon: Option<Arc<Image>>,
) -> E {
    if dragged_file(path).is_none() {
        return element;
    }
    let path = PathBuf::from(path);
    arm(element, PrivateFileDrag(path.clone()), path, recorded, icon)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("ardia-file-drag-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::canonicalize(&dir).unwrap()
    }

    fn download(state: &str, path: &str) -> Download {
        serde_json::from_value(serde_json::json!({
            "id": "d1",
            "path": path,
            "state": state,
        }))
        .unwrap()
    }

    #[test]
    fn only_a_file_verified_off_the_ui_thread_leaves_the_window() {
        let dir = scratch("outbound");
        let file = dir.join("report.pdf");
        std::fs::write(&file, b"pdf").unwrap();
        assert!(outbound(&file).is_none(), "nothing leaves before a drag");
        let serial = begin_check(&file);
        assert!(
            outbound(&file).is_none(),
            "nothing leaves while the check runs"
        );
        assert!(finish_check(serial, verified_file(&file, None)));
        assert_eq!(
            outbound(&file).map(|files| files.entries().to_vec()),
            Some(vec![(file.clone(), false)])
        );
        assert!(!rejected(&file));
        assert!(
            outbound(&dir.join("other.pdf")).is_none(),
            "a check only vouches for its own file"
        );
        let gone = dir.join("gone.pdf");
        let serial = begin_check(&gone);
        assert!(outbound(&file).is_none(), "a new drag drops the old check");
        assert!(finish_check(serial, verified_file(&gone, None)));
        assert!(rejected(&gone));
        assert!(outbound(&gone).is_none());
        forget_verdict(&gone);
        assert!(!rejected(&gone));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_check_from_an_earlier_drag_never_vouches_for_a_later_one() {
        let dir = scratch("stale");
        let file = dir.join("report.pdf");
        std::fs::write(&file, b"pdf").unwrap();
        let earlier = begin_check(&file);
        let later = begin_check(&file);
        assert!(
            !finish_check(earlier, verified_file(&file, None)),
            "the earlier drag's answer is dropped"
        );
        assert!(
            outbound(&file).is_none(),
            "the later drag still waits for its own check"
        );
        assert!(!finish_check(earlier, None));
        assert!(
            !rejected(&file),
            "a stale failure leaves nothing behind either"
        );
        assert!(finish_check(later, verified_file(&file, None)));
        assert!(outbound(&file).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn relative_and_dotted_paths_never_drag() {
        let dir = scratch("dotted");
        let file = dir.join("report.pdf");
        std::fs::write(&file, b"pdf").unwrap();
        assert!(dragged_file("").is_none());
        assert!(dragged_file("report.pdf").is_none());
        assert!(dragged_file("./report.pdf").is_none());
        for dotted in ["./", "../", ".\\", "..\\"] {
            let mixed = PathBuf::from(format!(
                "{}{}{dotted}report.pdf",
                dir.display(),
                std::path::MAIN_SEPARATOR
            ));
            assert_eq!(
                plain_path(&mixed),
                !cfg!(windows) && dotted.ends_with('\\'),
                "{dotted}"
            );
        }
        let through_current = PathBuf::from(format!(
            "{}{}.{}report.pdf",
            dir.display(),
            std::path::MAIN_SEPARATOR,
            std::path::MAIN_SEPARATOR
        ));
        assert!(dragged_file(&through_current.to_string_lossy()).is_none());
        assert!(verified_file(&through_current, None).is_none());
        let through_parent = PathBuf::from(format!(
            "{}{sep}..{sep}{}{sep}report.pdf",
            dir.display(),
            dir.file_name().unwrap().to_string_lossy(),
            sep = std::path::MAIN_SEPARATOR
        ));
        assert!(dragged_file(&through_parent.to_string_lossy()).is_none());
        assert!(verified_file(&through_parent, None).is_none());
        assert!(dragged_file(&file.to_string_lossy()).is_some());
        assert!(verified_file(&file, None).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn deleted_files_and_folders_fail_the_check() {
        let dir = scratch("gone");
        let file = dir.join("report.pdf");
        std::fs::write(&file, b"pdf").unwrap();
        let recorded = verified_file(&file, None);
        assert!(recorded.is_some());
        std::fs::remove_file(&file).unwrap();
        assert!(verified_file(&file, None).is_none());
        assert!(verified_file(&file, recorded).is_none());
        assert!(verified_file(&dir, None).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_swapped_into_the_download_s_place_fails_its_recorded_identity() {
        let dir = scratch("swapped");
        let file = dir.join("report.pdf");
        std::fs::write(&file, b"pdf").unwrap();
        let recorded = verified_file(&file, None);
        assert!(verified_file(&file, recorded).is_some());
        let replacement = dir.join("replacement.pdf");
        std::fs::write(&replacement, b"other").unwrap();
        std::fs::rename(&replacement, &file).unwrap();
        assert!(
            verified_file(&file, recorded).is_none(),
            "the same path naming another file is refused"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_in_place_of_the_download_never_leaves_the_window() {
        let dir = scratch("symlink");
        let secret = dir.join("secret.txt");
        std::fs::write(&secret, b"secret").unwrap();
        let link = dir.join("report.pdf");
        std::os::unix::fs::symlink(&secret, &link).unwrap();
        let secret_identity = verified_file(&secret, None);
        assert!(verified_file(&link, None).is_none());
        assert!(verified_file(&link, secret_identity).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_folder_on_the_way_needs_the_recorded_identity() {
        let dir = scratch("linked-parent");
        let real = dir.join("real");
        std::fs::create_dir_all(&real).unwrap();
        let file = real.join("report.pdf");
        std::fs::write(&file, b"pdf").unwrap();
        let elsewhere = dir.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        let other = elsewhere.join("report.pdf");
        std::fs::write(&other, b"other").unwrap();
        let linked = dir.join("linked");
        std::os::unix::fs::symlink(&elsewhere, &linked).unwrap();
        let through_link = linked.join("report.pdf");
        assert!(
            verified_file(&through_link, None).is_none(),
            "without a recorded identity a symlinked folder is refused"
        );
        let recorded = verified_file(&file, None);
        assert!(
            verified_file(&through_link, recorded).is_none(),
            "a symlinked folder leading to another file fails the identity"
        );
        assert!(
            verified_file(&through_link, verified_file(&other, None)).is_some(),
            "the recorded file itself still drags from a symlinked Downloads folder"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_symlink_repointed_after_the_download_landed_is_refused() {
        let dir = scratch("repointed");
        let first = dir.join("first");
        let second = dir.join("second");
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        std::fs::write(first.join("report.pdf"), b"pdf").unwrap();
        std::fs::write(second.join("report.pdf"), b"other").unwrap();
        let downloads = dir.join("Downloads");
        std::os::unix::fs::symlink(&first, &downloads).unwrap();
        let path = downloads.join("report.pdf");
        let recorded = verified_file(&first.join("report.pdf"), None);
        assert!(verified_file(&path, recorded).is_some());
        std::fs::remove_file(&downloads).unwrap();
        std::os::unix::fs::symlink(&second, &downloads).unwrap();
        assert!(
            verified_file(&path, recorded).is_none(),
            "the same path now reaching another file is refused"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_finished_downloads_with_a_plain_path_drag() {
        let dir = scratch("states");
        let path = dir.join("photo.png").to_string_lossy().into_owned();
        assert!(draggable_download(&download("finished", &path)));
        for state in ["downloading", "failed", "cancelled"] {
            assert!(!draggable_download(&download(state, &path)), "{state}");
        }
        assert!(!draggable_download(&download("finished", "")));
        assert!(!draggable_download(&download("finished", "photo.png")));
        let dotted = format!(
            "{}{sep}..{sep}photo.png",
            dir.display(),
            sep = std::path::MAIN_SEPARATOR
        );
        assert!(!draggable_download(&download("finished", &dotted)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
