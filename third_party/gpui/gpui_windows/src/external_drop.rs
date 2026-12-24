use std::path::PathBuf;
use std::sync::LazyLock;

use gpui::{ExternalItems, ExternalPaths, FileDropEvent, Pixels, Point};
use windows::Win32::{
    System::{
        Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, STGMEDIUM, TYMED_HGLOBAL},
        DataExchange::RegisterClipboardFormatW,
        Memory::{GlobalLock, GlobalSize, GlobalUnlock},
        Ole::{
            CF_HDROP, CF_UNICODETEXT, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK,
            DROPEFFECT_MOVE, DROPEFFECT_NONE, ReleaseStgMedium,
        },
    },
    UI::Shell::HDROP,
};
use windows::core::w;

use crate::clipboard::with_file_names;

static LINK: LazyLock<u16> =
    LazyLock::new(|| unsafe { RegisterClipboardFormatW(w!("UniformResourceLocatorW")) } as u16);

/// What a drag from outside the window carries. Files win; otherwise a link and
/// text arrive together, as they do on macOS.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Dropped {
    Paths(ExternalPaths),
    Items(ExternalItems),
}

impl Dropped {
    pub(crate) fn read(data: &IDataObject) -> Option<Self> {
        if let Some(files) = Held::in_format(data, CF_HDROP.0) {
            let mut paths = Vec::new();
            with_file_names(HDROP(unsafe { files.0.u.hGlobal }.0), |name| {
                paths.push(PathBuf::from(name))
            });
            if !paths.is_empty() {
                return Some(Self::Paths(ExternalPaths(paths.into_iter().collect())));
            }
        }
        let text_in = |format| Held::in_format(data, format).and_then(|held| held.text());
        let urls = text_in(*LINK)
            .map(|url| url.trim().to_owned())
            .filter(|url| !url.is_empty())
            .into_iter()
            .collect();
        let items = ExternalItems {
            paths: Vec::new(),
            urls,
            text: text_in(CF_UNICODETEXT.0).filter(|text| !text.is_empty()),
        };
        (!items.is_empty()).then_some(Self::Items(items))
    }

    pub(crate) fn entered_at(self, position: Point<Pixels>) -> FileDropEvent {
        match self {
            Self::Paths(paths) => FileDropEvent::Entered { position, paths },
            Self::Items(items) => FileDropEvent::ItemsEntered { position, items },
        }
    }
}

/// The effect to answer with, out of those the drag's source allows. A source
/// that is told an effect it didn't offer refuses the drop.
pub(crate) fn effect_among(allowed: DROPEFFECT) -> DROPEFFECT {
    [DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE]
        .into_iter()
        .find(|effect| allowed.0 & effect.0 != 0)
        .unwrap_or(DROPEFFECT_NONE)
}

struct Held(STGMEDIUM);

impl Held {
    fn in_format(data: &IDataObject, format: u16) -> Option<Self> {
        let format = FORMATETC {
            cfFormat: format,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        let held = Self(unsafe { data.GetData(&format) }.ok()?);
        (!unsafe { held.0.u.hGlobal }.is_invalid()).then_some(held)
    }

    fn text(&self) -> Option<String> {
        unsafe {
            let memory = self.0.u.hGlobal;
            let units = GlobalSize(memory) / size_of::<u16>();
            let start = GlobalLock(memory).cast::<u16>();
            if start.is_null() {
                return None;
            }
            let units = std::slice::from_raw_parts(start, units);
            let end = units
                .iter()
                .position(|unit| *unit == 0)
                .unwrap_or(units.len());
            let text = String::from_utf16_lossy(&units[..end]);
            GlobalUnlock(memory).ok();
            Some(text)
        }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        unsafe { ReleaseStgMedium(&mut self.0) };
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};

    use super::*;
    use crate::external_drag::{Handed, add_text};

    #[test]
    fn a_link_arrives_as_a_link_with_its_text_and_a_file_as_a_file() {
        std::thread::spawn(|| {
            unsafe { OleInitialize(None).unwrap() };
            {
                let program = std::env::current_exe().unwrap();
                let file = Handed::Files(vec![program.clone()]).data_object().unwrap();
                let Some(Dropped::Paths(paths)) = Dropped::read(&file) else {
                    panic!("a file arrives as a file");
                };
                assert_eq!(paths.paths().len(), 1);
                assert_eq!(paths.paths()[0].file_name(), program.file_name());

                let link = Handed::Text("A page".into()).data_object().unwrap();
                add_text(&link, *LINK, " https://a.test/ü ").unwrap();
                assert_eq!(
                    Dropped::read(&link),
                    Some(Dropped::Items(ExternalItems {
                        paths: Vec::new(),
                        urls: vec!["https://a.test/ü".into()],
                        text: Some("A page".into()),
                    }))
                );
            }
            unsafe { OleUninitialize() };
        })
        .join()
        .unwrap();
    }

    #[test]
    fn the_answer_is_always_an_effect_the_source_offers() {
        assert_eq!(
            effect_among(DROPEFFECT_COPY | DROPEFFECT_LINK),
            DROPEFFECT_COPY
        );
        assert_eq!(effect_among(DROPEFFECT_LINK), DROPEFFECT_LINK);
        assert_eq!(effect_among(DROPEFFECT_MOVE), DROPEFFECT_MOVE);
        assert_eq!(effect_among(DROPEFFECT_NONE), DROPEFFECT_NONE);
    }
}
