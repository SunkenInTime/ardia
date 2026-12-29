use std::{path::PathBuf, sync::LazyLock};

use gpui::{ExternalItems, ExternalPaths, FileDropEvent, Pixels, Point};
use gpui_util::ResultExt;
use windows::Win32::{
    Foundation::{HGLOBAL, S_OK},
    Globalization::{CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar},
    System::{
        Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, STGMEDIUM, TYMED_HGLOBAL},
        Ole::{
            CF_HDROP, CF_UNICODETEXT, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK,
            DROPEFFECT_NONE, ReleaseStgMedium,
        },
    },
    UI::Shell::HDROP,
};
use windows::core::w;

use crate::clipboard::{LockedGlobal, register_clipboard_format, wide_text, with_file_names};

static WIDE_URL: LazyLock<u16> =
    LazyLock::new(|| register_clipboard_format(w!("UniformResourceLocatorW")) as u16);
static ANSI_URL: LazyLock<u16> =
    LazyLock::new(|| register_clipboard_format(w!("UniformResourceLocator")) as u16);

struct TooBig;

struct Medium(STGMEDIUM);

impl Medium {
    fn read(data: &IDataObject, format: u16) -> Option<Self> {
        let wanted = FORMATETC {
            cfFormat: format,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        if unsafe { data.QueryGetData(&wanted) } != S_OK {
            return None;
        }
        let medium = Self(unsafe { data.GetData(&wanted) }.log_err()?);
        let in_memory = medium.0.tymed == TYMED_HGLOBAL.0 as u32;
        (in_memory && !medium.global().is_invalid()).then_some(medium)
    }

    fn global(&self) -> HGLOBAL {
        unsafe { self.0.u.hGlobal }
    }

    fn text(
        data: &IDataObject,
        format: u16,
        decode: fn(&[u8]) -> String,
    ) -> Result<Option<String>, TooBig> {
        let Some(medium) = Self::read(data, format) else {
            return Ok(None);
        };
        let Some(locked) = LockedGlobal::lock(medium.global()) else {
            return Ok(None);
        };
        let bytes = locked.as_bytes();
        if !ExternalItems::fits(bytes.len()) {
            return Err(TooBig);
        }
        Ok(Some(decode(bytes)))
    }
}

impl Drop for Medium {
    fn drop(&mut self) {
        unsafe { ReleaseStgMedium(&mut self.0) };
    }
}

fn ansi_text(bytes: &[u8]) -> String {
    text_in(CP_ACP, bytes)
}

fn text_in(code_page: u32, bytes: &[u8]) -> String {
    let end = bytes
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(bytes.len());
    let mut wide = vec![0; end];
    let flags = MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0);
    let length = unsafe { MultiByteToWideChar(code_page, flags, &bytes[..end], Some(&mut wide)) };
    String::from_utf16_lossy(&wide[..length as usize])
}

fn files(data: &IDataObject) -> Option<ExternalPaths> {
    let medium = Medium::read(data, CF_HDROP.0)?;
    let mut paths = Vec::new();
    with_file_names(HDROP(medium.global().0), |name| {
        paths.push(PathBuf::from(name))
    });
    (!paths.is_empty()).then(|| ExternalPaths(paths.into()))
}

fn items(data: &IDataObject) -> Option<ExternalItems> {
    let url = match Medium::text(data, *WIDE_URL, wide_text) {
        Ok(Some(url)) if !url.trim().is_empty() => Ok(Some(url)),
        Ok(_) => Medium::text(data, *ANSI_URL, ansi_text),
        Err(TooBig) => Err(TooBig),
    };
    let text = Medium::text(data, CF_UNICODETEXT.0, wide_text);
    let text = text.ok().flatten().map(|text| text.replace("\r\n", "\n"));
    let too_big = url.is_err();
    ExternalItems::from_drag(url.ok().flatten(), text, too_big)
}

pub(crate) fn entered(data: &IDataObject, position: Point<Pixels>) -> Option<FileDropEvent> {
    if let Some(paths) = files(data) {
        return Some(FileDropEvent::Entered { position, paths });
    }
    items(data).map(|items| FileDropEvent::ItemsEntered { position, items })
}

pub(crate) fn effect(allowed: DROPEFFECT, takes_drag: bool) -> DROPEFFECT {
    [DROPEFFECT_COPY, DROPEFFECT_LINK]
        .into_iter()
        .find(|effect| takes_drag && allowed.contains(*effect))
        .unwrap_or(DROPEFFECT_NONE)
}

#[cfg(test)]
mod tests;
