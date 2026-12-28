use super::{BrowserState, WindowId, download_visible_in};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowDownloads {
    pub part: Option<f64>,
    pub paused: bool,
}

pub fn downloads_running_in(state: &BrowserState, window: &WindowId) -> Option<WindowDownloads> {
    let mut running = 0usize;
    let mut measured = 0usize;
    let mut paused = 0usize;
    let (mut received, mut total) = (0.0, 0.0);
    for download in state.downloads.items().iter() {
        if !download.is_active() || !download_visible_in(state, download, window) {
            continue;
        }
        running += 1;
        paused += usize::from(download.paused);
        if let Some((done, size)) = download.progress_bytes() {
            measured += 1;
            received += done;
            total += size;
        }
    }
    (running > 0).then(|| WindowDownloads {
        part: (measured == running).then(|| received / total),
        paused: paused == running,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::downloads::{Download, DownloadList};
    use crate::windows::{BrowserWindow, WindowKind};
    use serde_json::json;
    use std::sync::Arc;

    fn running(rows: &[(&str, f64, f64, bool)]) -> Option<WindowDownloads> {
        let mut state = BrowserState::default();
        let window = WindowId::new("w");
        let profile = crate::ids::ProfileId::new("default");
        let shown = BrowserWindow::new(window.clone(), WindowKind::Main, profile, 0);
        Arc::make_mut(&mut state.windows).insert(window.clone(), Arc::new(shown));
        let rows: Vec<Download> = rows
            .iter()
            .map(|(state, received, total, paused)| {
                serde_json::from_value(json!({
                    "id": format!("{state}-{received}-{total}"),
                    "state": state,
                    "received": received,
                    "total": total,
                    "paused": paused,
                }))
                .unwrap()
            })
            .collect();
        state.downloads = Arc::new(DownloadList {
            items: rows.into_iter().map(Arc::new).collect(),
            ..DownloadList::default()
        });
        downloads_running_in(&state, &window)
    }

    #[test]
    fn running_downloads_add_up_by_size() {
        assert_eq!(running(&[("finished", 5.0, 5.0, false)]), None);
        assert_eq!(
            running(&[
                ("downloading", 10.0, 100.0, false),
                ("downloading", 290.0, 300.0, true)
            ]),
            Some(WindowDownloads {
                part: Some(0.75),
                paused: false
            })
        );
        assert_eq!(
            running(&[("downloading", 1.0, 2.0, true)]),
            Some(WindowDownloads {
                part: Some(0.5),
                paused: true
            })
        );
        assert_eq!(
            running(&[
                ("downloading", 1.0, 2.0, false),
                ("downloading", 1.0, 0.0, false)
            ]),
            Some(WindowDownloads {
                part: None,
                paused: false
            })
        );
    }
}
