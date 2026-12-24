use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use gpui::ExternalDragPayload;
use windows::Win32::{
    Foundation::{GlobalFree, HGLOBAL, HWND},
    System::{
        Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL},
        Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
        Ole::{CF_UNICODETEXT, DROPEFFECT_COPY, DROPEFFECT_LINK},
    },
    UI::Shell::{
        BHID_DataObject, Common::ITEMIDLIST, ILFree, IShellItemArray, SHCreateDataObject,
        SHCreateShellItemArrayFromIDLists, SHDoDragDrop, SHParseDisplayName,
    },
};
use windows::core::HSTRING;

/// What a drag hands over once the pointer leaves the window, owned so that it
/// outlives the event that started it.
pub(crate) enum Handed {
    Files(Vec<PathBuf>),
    Text(String),
}

impl Handed {
    pub(crate) fn from_payload(payload: &ExternalDragPayload) -> Option<Self> {
        match payload {
            ExternalDragPayload::Files(paths) => {
                let files: Vec<_> = paths
                    .entries()
                    .iter()
                    .map(|(path, _)| path.clone())
                    .collect();
                (!files.is_empty()).then_some(Self::Files(files))
            }
            ExternalDragPayload::Text(text) => (!text.is_empty()).then(|| Self::Text(text.clone())),
        }
    }

    pub(crate) fn data_object(&self) -> Result<IDataObject> {
        match self {
            Self::Files(paths) => files_object(paths),
            Self::Text(text) => text_object(text),
        }
    }

    /// Runs the system's drag loop, which returns once the person lets go or
    /// presses Escape. Nothing of the app may be borrowed while it runs.
    pub(crate) fn drag_from(&self, window: HWND) -> Result<()> {
        let data = self.data_object()?;
        unsafe { SHDoDragDrop(Some(window), &data, None, DROPEFFECT_COPY | DROPEFFECT_LINK) }?;
        Ok(())
    }
}

struct ItemIds(Vec<*const ITEMIDLIST>);

impl ItemIds {
    fn add(&mut self, path: &Path) -> Result<()> {
        let mut id = std::ptr::null_mut();
        unsafe { SHParseDisplayName(&HSTRING::from(path.as_os_str()), None, &mut id, 0, None) }
            .context("the file to drag is gone")?;
        self.0.push(id);
        Ok(())
    }
}

impl Drop for ItemIds {
    fn drop(&mut self) {
        for id in self.0.drain(..) {
            unsafe { ILFree(Some(id)) };
        }
    }
}

fn files_object(paths: &[PathBuf]) -> Result<IDataObject> {
    let mut ids = ItemIds(Vec::with_capacity(paths.len()));
    for path in paths {
        ids.add(path)?;
    }
    let items: IShellItemArray = unsafe { SHCreateShellItemArrayFromIDLists(&ids.0) }?;
    Ok(unsafe { items.BindToHandler(None, &BHID_DataObject) }?)
}

fn text_object(text: &str) -> Result<IDataObject> {
    let data: IDataObject = unsafe { SHCreateDataObject(None, None, None) }?;
    add_text(&data, CF_UNICODETEXT.0, text)?;
    Ok(data)
}

pub(crate) fn add_text(data: &IDataObject, format: u16, text: &str) -> Result<()> {
    let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
    unsafe {
        let memory: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, size_of_val(units.as_slice()))?;
        let copied = GlobalLock(memory);
        if copied.is_null() {
            let _ = GlobalFree(Some(memory));
            anyhow::bail!("the text to drag couldn't be copied");
        }
        std::ptr::copy_nonoverlapping(units.as_ptr(), copied.cast(), units.len());
        GlobalUnlock(memory).ok();
        let format = FORMATETC {
            cfFormat: format,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        let medium = STGMEDIUM {
            tymed: TYMED_HGLOBAL.0 as u32,
            u: STGMEDIUM_0 { hGlobal: memory },
            pUnkForRelease: std::mem::ManuallyDrop::new(None),
        };
        if let Err(problem) = data.SetData(&format, &medium, true) {
            let _ = GlobalFree(Some(memory));
            return Err(problem.into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::Ole::{CF_HDROP, OleInitialize, OleUninitialize, ReleaseStgMedium};
    use windows::Win32::UI::Shell::HDROP;

    use super::*;
    use crate::clipboard::with_file_names;

    fn held(data: &IDataObject, format: u16) -> Option<STGMEDIUM> {
        let format = FORMATETC {
            cfFormat: format,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        unsafe { data.GetData(&format) }.ok()
    }

    #[test]
    fn dragged_files_and_text_arrive_as_other_programs_expect_them() {
        std::thread::spawn(|| {
            unsafe { OleInitialize(None).unwrap() };
            let folder =
                std::env::temp_dir().join(format!("gpui-external-drag-{}", std::process::id()));
            std::fs::create_dir_all(&folder).unwrap();
            let files: Vec<PathBuf> = ["one ü.txt", "two.pdf"]
                .map(|name| folder.join(name))
                .to_vec();
            for file in &files {
                std::fs::write(file, "x").unwrap();
            }
            {
                let data = Handed::Files(files.clone()).data_object().unwrap();
                let mut medium = held(&data, CF_HDROP.0).unwrap();
                let mut found = Vec::new();
                with_file_names(HDROP(unsafe { medium.u.hGlobal }.0), |name| {
                    found.push(PathBuf::from(name))
                });
                unsafe { ReleaseStgMedium(&mut medium) };
                let short = |paths: &[PathBuf]| -> Vec<_> {
                    paths
                        .iter()
                        .map(|path| path.file_name().unwrap().to_owned())
                        .collect()
                };
                assert_eq!(short(&found), short(&files));

                let data = Handed::Text("https://a.test/ü".into())
                    .data_object()
                    .unwrap();
                let mut medium = held(&data, CF_UNICODETEXT.0).unwrap();
                let text = unsafe {
                    let start = GlobalLock(medium.u.hGlobal).cast::<u16>();
                    let length = (0..).take_while(|at| *start.add(*at) != 0).count();
                    let text = String::from_utf16_lossy(std::slice::from_raw_parts(start, length));
                    GlobalUnlock(medium.u.hGlobal).ok();
                    text
                };
                unsafe { ReleaseStgMedium(&mut medium) };
                assert_eq!(text, "https://a.test/ü");
                let gone = folder.join("gone.txt");
                assert!(Handed::Files(vec![gone]).data_object().is_err());
            }
            std::fs::remove_dir_all(&folder).unwrap();
            unsafe { OleUninitialize() };
        })
        .join()
        .unwrap();
    }
}
