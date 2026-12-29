use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RichNotification {
    pub id: String,
    pub title: String,
    pub body: String,
    pub subtitle: Option<String>,
    pub silent: bool,
    pub icon: Option<PathBuf>,
    pub thread: Option<String>,
    pub dismissible: bool,
    pub info: Vec<(String, String)>,
}

impl RichNotification {
    pub fn post_token(&self) -> Option<u64> {
        self.info
            .iter()
            .find(|(key, _)| key == "postToken")
            .and_then(|(_, value)| value.parse().ok())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct NotificationResponse {
    pub id: String,
    pub action: String,
    pub activation_token: Option<String>,
    pub info: Vec<(String, String)>,
}

pub type Responder = Arc<dyn Fn(NotificationResponse) + Send + Sync>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum IconPosted {
    #[default]
    None,
    Attached,
    Copied,
    Rejected(Option<i64>),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PostReport {
    pub failed: bool,
    pub error_domain: Option<String>,
    pub error_code: Option<i64>,
    pub icon: IconPosted,
}

pub type PostDone = Box<dyn FnOnce(PostReport) + Send>;
