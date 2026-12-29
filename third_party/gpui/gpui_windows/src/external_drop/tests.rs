use std::mem::ManuallyDrop;

use gpui::{point, px};
use windows::Win32::{
    Foundation::{DV_E_FORMATETC, E_NOTIMPL},
    Globalization::{CP_UTF8, GetACP},
    System::{
        Com::{IAdviseSink, IDataObject_Impl, IEnumFORMATETC, IEnumSTATDATA, STGMEDIUM_0},
        Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
        Ole::{CF_DIB, DROPEFFECT_MOVE},
    },
};
use windows::core::{BOOL, HRESULT, Ref, Result, implement};

use super::*;

#[implement(IDataObject)]
struct Dragged(Vec<(u16, Vec<u8>)>);

impl Dragged {
    fn bytes(&self, format: *const FORMATETC) -> Option<&[u8]> {
        let wanted = unsafe { &*format };
        let (_, bytes) = self
            .0
            .iter()
            .find(|(format, _)| *format == wanted.cfFormat)?;
        Some(bytes)
    }
}

#[allow(non_snake_case)]
impl IDataObject_Impl for Dragged_Impl {
    fn GetData(&self, format: *const FORMATETC) -> Result<STGMEDIUM> {
        let bytes = self.bytes(format).ok_or(DV_E_FORMATETC)?;
        let global = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len()) }?;
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), GlobalLock(global).cast(), bytes.len());
            GlobalUnlock(global).ok();
        }
        Ok(STGMEDIUM {
            tymed: TYMED_HGLOBAL.0 as u32,
            u: STGMEDIUM_0 { hGlobal: global },
            pUnkForRelease: ManuallyDrop::new(None),
        })
    }

    fn GetDataHere(&self, _: *const FORMATETC, _: *mut STGMEDIUM) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn QueryGetData(&self, format: *const FORMATETC) -> HRESULT {
        self.bytes(format).map_or(DV_E_FORMATETC, |_| S_OK)
    }

    fn GetCanonicalFormatEtc(&self, _: *const FORMATETC, _: *mut FORMATETC) -> HRESULT {
        E_NOTIMPL
    }

    fn SetData(&self, _: *const FORMATETC, _: *const STGMEDIUM, _: BOOL) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn EnumFormatEtc(&self, _: u32) -> Result<IEnumFORMATETC> {
        Err(E_NOTIMPL.into())
    }

    fn DAdvise(&self, _: *const FORMATETC, _: u32, _: Ref<'_, IAdviseSink>) -> Result<u32> {
        Err(E_NOTIMPL.into())
    }

    fn DUnadvise(&self, _: u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn EnumDAdvise(&self) -> Result<IEnumSTATDATA> {
        Err(E_NOTIMPL.into())
    }
}

fn wide(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .chain([0])
        .flat_map(u16::to_ne_bytes)
        .collect()
}

fn file_list(names: &[&str]) -> Vec<u8> {
    let header = [20u32, 0, 0, 0, 1];
    let mut bytes: Vec<u8> = header.into_iter().flat_map(u32::to_ne_bytes).collect();
    bytes.extend(names.iter().flat_map(|name| wide(name)));
    bytes.extend([0, 0]);
    bytes
}

fn dropped(formats: &[(u16, Vec<u8>)]) -> Option<(Vec<PathBuf>, ExternalItems)> {
    let data: IDataObject = Dragged(formats.to_vec()).into();
    let at = point(px(3.), px(4.));
    match entered(&data, at)? {
        FileDropEvent::Entered { position, paths } => {
            assert_eq!(position, at);
            Some((paths.paths().to_vec(), ExternalItems::default()))
        }
        FileDropEvent::ItemsEntered { position, items } => {
            assert_eq!(position, at);
            Some((Vec::new(), items))
        }
        other => panic!("{other:?}"),
    }
}

fn items(url: Option<&str>, text: Option<&str>) -> Option<(Vec<PathBuf>, ExternalItems)> {
    let items = ExternalItems {
        paths: Vec::new(),
        urls: url.map(str::to_owned).into_iter().collect(),
        text: text.map(str::to_owned),
        links_left_out: false,
    };
    Some((Vec::new(), items))
}

#[test]
fn a_dragged_link_brings_its_address_and_text() {
    let page = "https://example.com/caf\u{e9}?q=\u{1f600}";
    let text = (CF_UNICODETEXT.0, wide("An example"));
    assert_eq!(
        dropped(&[(*WIDE_URL, wide(page)), text.clone()]),
        items(Some(page), Some("An example"))
    );
    assert_eq!(
        dropped(&[(*ANSI_URL, b"https://example.com/\0junk".to_vec()), text]),
        items(Some("https://example.com/"), Some("An example"))
    );
}

#[test]
fn an_older_links_address_is_read_in_this_computers_encoding() {
    let western = 1252;
    let page = "https://example.com/caf\u{e9}";
    for (code_page, bytes) in [
        (western, &b"https://example.com/caf\xe9\0junk"[..]),
        (CP_UTF8, &b"https://example.com/caf\xc3\xa9"[..]),
    ] {
        assert_eq!(text_in(code_page, bytes), page, "{code_page}");
    }
    for blank in ["", " \t", "\0https://example.com/hidden"] {
        let link = (*ANSI_URL, b"https://example.com/".to_vec());
        assert_eq!(
            dropped(&[(*WIDE_URL, wide(blank)), link]),
            items(Some("https://example.com/"), None),
            "{blank:?}"
        );
    }
    let bytes = b"https://example.com/\xc3\xa9";
    let here = text_in(unsafe { GetACP() }, bytes);
    let link = (*ANSI_URL, bytes.to_vec());
    assert_eq!(dropped(&[link]), items(Some(&here), None));
}

#[test]
fn dragged_text_arrives_alone_with_plain_line_ends() {
    let mut text = wide("two\r\nlines");
    text.extend([b'x'; 7]);
    assert_eq!(
        dropped(&[(CF_UNICODETEXT.0, text)]),
        items(None, Some("two\nlines"))
    );
}

#[test]
fn files_win_over_the_address_and_text_beside_them() {
    let names = ["C:\\a\\one.url", "C:\\b c\\two.pdf"];
    let files = (CF_HDROP.0, file_list(&names));
    let link = (*WIDE_URL, wide("https://example.com/"));
    let paths = names.map(PathBuf::from).to_vec();
    assert_eq!(
        dropped(&[link.clone(), files]),
        Some((paths, ExternalItems::default()))
    );
    assert_eq!(
        dropped(&[(CF_HDROP.0, file_list(&[])), link]),
        items(Some("https://example.com/"), None)
    );
}

#[test]
fn oversized_text_is_left_out_whole_and_keeps_the_link_beside_it() {
    let page = "https://example.com/";
    let link = (*WIDE_URL, wide(page));
    let text = |bytes: usize| "a".repeat(bytes / 2 - 1);
    let most = text(ExternalItems::MAX_BYTES);
    let kept = (CF_UNICODETEXT.0, wide(&most));
    let long = wide(&text(ExternalItems::MAX_BYTES + 2));
    let too_long = (CF_UNICODETEXT.0, long.clone());
    let files = (CF_HDROP.0, file_list(&["C:\\a.txt"]));
    let paths = vec![PathBuf::from("C:\\a.txt")];
    let short = (CF_UNICODETEXT.0, wide("An example"));
    let older = (*ANSI_URL, page.as_bytes().to_vec());
    let both = [(*WIDE_URL, long.clone()), older, short.clone()];
    let beside_short = |format| dropped(&[(format, long.clone()), short.clone()]);
    let only_short = items(None, Some("An example")).map(|(paths, items)| {
        let links_left_out = true;
        (
            paths,
            ExternalItems {
                links_left_out,
                ..items
            },
        )
    });
    for (case, as_expected) in [
        (
            "the most that fits",
            dropped(&[link.clone(), kept]) == items(Some(page), Some(&most)),
        ),
        (
            "a link beside it",
            dropped(&[link, too_long.clone()]) == items(Some(page), None),
        ),
        ("alone", dropped(std::slice::from_ref(&too_long)).is_none()),
        (
            "files beside it",
            dropped(&[files, too_long]) == Some((paths, ExternalItems::default())),
        ),
        ("a long address", beside_short(*WIDE_URL) == only_short),
        (
            "a long address in both formats",
            dropped(&both) == only_short,
        ),
        (
            "a long older address",
            beside_short(*ANSI_URL) == only_short,
        ),
    ] {
        assert!(as_expected, "{case}");
    }
}

#[test]
fn oversized_text_is_never_decoded() {
    let long = vec![b'a'; ExternalItems::MAX_BYTES + 2];
    let data: IDataObject = Dragged(vec![(CF_UNICODETEXT.0, long)]).into();
    let text = Medium::text(&data, CF_UNICODETEXT.0, |_| panic!("decoded"));
    assert!(matches!(text, Err(TooBig)));
}

#[test]
fn a_drag_without_files_links_or_text_is_refused() {
    assert_eq!(dropped(&[]), None);
    assert_eq!(dropped(&[(CF_DIB.0, vec![0; 40])]), None);
    assert_eq!(
        dropped(&[(*WIDE_URL, wide(" ")), (CF_UNICODETEXT.0, Vec::new())]),
        None
    );
}

#[test]
fn the_answer_is_one_the_source_allows() {
    let all = DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK;
    for (allowed, taken, answer) in [
        (all, true, DROPEFFECT_COPY),
        (DROPEFFECT_LINK | DROPEFFECT_MOVE, true, DROPEFFECT_LINK),
        (DROPEFFECT_MOVE, true, DROPEFFECT_NONE),
        (all, false, DROPEFFECT_NONE),
    ] {
        assert_eq!(effect(allowed, taken), answer, "{allowed:?} {taken}");
    }
}
