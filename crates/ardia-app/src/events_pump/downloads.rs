use ardia_engine::DownloadItem;
use ardia_state::DownloadId;
use ardia_state::downloads::{Download, DownloadFailureReason, DownloadState};

pub fn state_download(profile: Option<String>, item: &DownloadItem) -> Download {
    let state = DownloadState::from_key(&item.state).unwrap_or_default();
    Download {
        id: DownloadId::new(item.id.as_str()),
        url: item.url.clone(),
        filename: item.filename.clone(),
        path: item.path.clone(),
        state,
        failure_reason: download_failure_reason(state, item.error.as_deref()),
        paused: item.paused,
        dangerous: item.dangerous.then_some(true),
        received: if item.received.is_finite() {
            item.received.max(0.0)
        } else {
            0.0
        },
        total: if item.total.is_finite() {
            item.total
        } else {
            -1.0
        },
        speed: if item.speed.is_finite() {
            item.speed.max(0.0)
        } else {
            0.0
        },
        mime_type: item.mime_type.clone(),
        profile,
        off_the_record: item.off_the_record.then_some(true),
        staging: None,
        start_time: (item.start_time.is_finite() && item.start_time > 0.0)
            .then_some(item.start_time),
        file: None,
        tab: item.tab,
        extra: Default::default(),
    }
}

fn download_failure_reason(
    state: DownloadState,
    reason: Option<&str>,
) -> Option<DownloadFailureReason> {
    use DownloadFailureReason::*;
    if state != DownloadState::Failed {
        return None;
    }
    Some(match reason? {
        "FILE_ACCESS_DENIED" => AccessDenied,
        "FILE_NO_SPACE" => DiskFull,
        "FILE_NAME_TOO_LONG" => PathTooLong,
        "FILE_TOO_LARGE" => FileTooLarge,
        "FILE_FAILED" | "FILE_TOO_SHORT" | "FILE_HASH_MISMATCH" | "FILE_SAME_AS_SOURCE" => File,
        "FILE_BLOCKED"
        | "LOCAL_DOWNLOAD_BLOCKED"
        | "FILE_VIRUS_INFECTED"
        | "FILE_SECURITY_CHECK_FAILED" => Blocked,
        "FILE_TRANSIENT_ERROR" => Transient,
        "NETWORK_FAILED"
        | "NETWORK_TIMEOUT"
        | "NETWORK_DISCONNECTED"
        | "NETWORK_SERVER_DOWN"
        | "NETWORK_INVALID_REQUEST" => Network,
        "SERVER_FAILED"
        | "SERVER_NO_RANGE"
        | "SERVER_BAD_CONTENT"
        | "SERVER_UNAUTHORIZED"
        | "SERVER_CERT_PROBLEM"
        | "SERVER_FORBIDDEN"
        | "SERVER_UNREACHABLE"
        | "SERVER_CONTENT_LENGTH_MISMATCH"
        | "SERVER_CROSS_ORIGIN_REDIRECT" => Server,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::DownloadFailureReason;
    use crate::events_pump::state_download;
    use ardia_engine::DownloadItem;

    #[test]
    fn only_failed_downloads_keep_known_chromium_interrupt_reasons() {
        use DownloadFailureReason::*;
        for (error, expected) in [
            ("FILE_ACCESS_DENIED", Some(AccessDenied)),
            ("FILE_NO_SPACE", Some(DiskFull)),
            ("FILE_NAME_TOO_LONG", Some(PathTooLong)),
            ("FILE_TOO_LARGE", Some(FileTooLarge)),
            ("FILE_FAILED", Some(File)),
            ("FILE_BLOCKED", Some(Blocked)),
            ("FILE_TRANSIENT_ERROR", Some(Transient)),
            ("NETWORK_DISCONNECTED", Some(Network)),
            ("SERVER_FORBIDDEN", Some(Server)),
            ("NETWORK_FAILED https://private.example/", None),
            ("NONE", None),
        ] {
            let mut item: DownloadItem = serde_json::from_value(serde_json::json!({
                "id": "d", "state": "failed", "error": error
            }))
            .unwrap();
            let failed = state_download(None, &item);
            assert_eq!(failed.failure_reason, expected);
            assert!(!serde_json::to_string(&failed).unwrap().contains(error));
            item.state = "downloading".into();
            assert_eq!(state_download(None, &item).failure_reason, None);
        }
    }
}
