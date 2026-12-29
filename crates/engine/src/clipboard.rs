use crate::reply::Reply;

pub trait ClipboardText {
    fn read_clipboard_text(&self, only_private: bool) -> Reply<String>;
    fn write_private_clipboard_text(&self, text: &str);
}
