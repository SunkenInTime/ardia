use std::sync::atomic::{AtomicBool, Ordering};
pub use webkit::passkeys::*;

use ui::settings::engines::{PasskeyAccess, PasskeyStatus};

use crate::coordinator::AppCoordinator;

static REQUESTING: AtomicBool = AtomicBool::new(false);

pub fn status_of(device_configured: bool, state: isize) -> PasskeyStatus {
    if !device_configured {
        return PasskeyStatus::DeviceNotConfigured;
    }
    match state {
        0 => PasskeyStatus::Authorized,
        1 => PasskeyStatus::Denied,
        _ => PasskeyStatus::NotDetermined,
    }
}

pub fn access() -> PasskeyAccess {
    authorization()
        .map(|(configured, state)| PasskeyAccess {
            entitled: true,
            status: status_of(configured, state),
        })
        .unwrap_or_default()
}

impl AppCoordinator {
    pub fn webkit_passkey_access_now(&self) -> PasskeyAccess {
        if self.offers_webkit() {
            access()
        } else {
            PasskeyAccess::default()
        }
    }

    pub fn passkey_request_pending(&self) -> bool {
        REQUESTING.load(Ordering::Acquire)
    }

    pub fn request_passkey_access(&self) {
        if !self.offers_webkit() || REQUESTING.swap(true, Ordering::AcqRel) {
            return;
        }
        self.mark_dirty();
        let me = self.weak();
        request(move || {
            REQUESTING.store(false, Ordering::Release);
            if let Some(coordinator) = me.upgrade() {
                coordinator.post(|c| {
                    c.mark_dirty();
                    c.signal.emit(ui::host_data::HostTopics::ALL);
                });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statuses_follow_the_old_mapping() {
        assert_eq!(status_of(false, 0), PasskeyStatus::DeviceNotConfigured);
        assert_eq!(status_of(true, 0), PasskeyStatus::Authorized);
        assert_eq!(status_of(true, 1), PasskeyStatus::Denied);
        assert_eq!(status_of(true, 2), PasskeyStatus::NotDetermined);
        assert_eq!(status_of(true, 9), PasskeyStatus::NotDetermined);
    }
}
