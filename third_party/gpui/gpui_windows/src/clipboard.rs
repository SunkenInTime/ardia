use std::{sync::LazyLock, thread, time::Duration};

use anyhow::Result;
use collections::FxHashMap;
use itertools::Itertools;
use windows::Win32::{
    Foundation::{HANDLE, HGLOBAL},
    System::{
        DataExchange::{
            CloseClipboard, CountClipboardFormats, EmptyClipboard, EnumClipboardFormats,
            GetClipboardData, GetClipboardFormatNameW, OpenClipboard, RegisterClipboardFormatW,
            SetClipboardData,
        },
        Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock},
        Ole::{CF_DIB, CF_HDROP, CF_UNICODETEXT},
    },
    UI::Shell::{DragQueryFileW, HDROP},
};
use windows::core::{Owned, PCWSTR};

use gpui::{
    ClipboardEntry, ClipboardItem, ClipboardString, ExternalPaths, Image, ImageFormat, hash,
};

const DRAGDROP_GET_FILES_COUNT: u32 = 0xFFFFFFFF;
const OPEN_ATTEMPTS: u32 = 10;
const OPEN_RETRY_DELAY: Duration = Duration::from_millis(10);

static CLIPBOARD_HASH_FORMAT: LazyLock<u32> =
    LazyLock::new(|| register_clipboard_format(windows::core::w!("GPUI internal text hash")));
static CLIPBOARD_METADATA_FORMAT: LazyLock<u32> =
    LazyLock::new(|| register_clipboard_format(windows::core::w!("GPUI internal metadata")));
static CLIPBOARD_SVG_FORMAT: LazyLock<u32> =
    LazyLock::new(|| register_clipboard_format(windows::core::w!("image/svg+xml")));
static CLIPBOARD_GIF_FORMAT: LazyLock<u32> =
    LazyLock::new(|| register_clipboard_format(windows::core::w!("GIF")));
static CLIPBOARD_PNG_FORMAT: LazyLock<u32> =
    LazyLock::new(|| register_clipboard_format(windows::core::w!("PNG")));
static CLIPBOARD_JPG_FORMAT: LazyLock<u32> =
    LazyLock::new(|| register_clipboard_format(windows::core::w!("JFIF")));

static IMAGE_FORMATS_MAP: LazyLock<FxHashMap<u32, ImageFormat>> = LazyLock::new(|| {
    let mut map = FxHashMap::default();
    map.insert(*CLIPBOARD_PNG_FORMAT, ImageFormat::Png);
    map.insert(*CLIPBOARD_GIF_FORMAT, ImageFormat::Gif);
    map.insert(*CLIPBOARD_JPG_FORMAT, ImageFormat::Jpeg);
    map.insert(*CLIPBOARD_SVG_FORMAT, ImageFormat::Svg);
    map
});

fn register_clipboard_format(format: PCWSTR) -> u32 {
    let ret = unsafe { RegisterClipboardFormatW(format) };
    if ret == 0 {
        panic!(
            "Error when registering clipboard format: {}",
            std::io::Error::last_os_error()
        );
    }
    log::debug!(
        "Registered clipboard format {} as {}",
        unsafe { format.display() },
        ret
    );
    ret
}

fn get_clipboard_data(format: u32) -> Option<LockedGlobal> {
    let global = HGLOBAL(unsafe { GetClipboardData(format).ok() }?.0);
    LockedGlobal::lock(global)
}

pub(crate) fn write_to_clipboard(item: ClipboardItem) -> bool {
    let Some(_clip) = ClipboardGuard::open() else {
        return false;
    };

    let result: Result<bool> = (|| {
        unsafe { EmptyClipboard()? };
        let mut written = false;
        let has_png = item.entries().iter().any(
            |entry| matches!(entry, ClipboardEntry::Image(image) if image.format == ImageFormat::Png),
        );
        for entry in item.entries() {
            match entry {
                ClipboardEntry::String(string) => {
                    write_string(string)?;
                    written = true;
                }
                ClipboardEntry::Image(image) => written |= write_image(image, has_png)?,
                ClipboardEntry::ExternalPaths(_) => {}
            }
        }
        Ok(written)
    })();

    result.unwrap_or_else(|e| {
        log::error!("Failed to write to clipboard: {e}");
        false
    })
}

pub(crate) fn read_from_clipboard() -> Option<ClipboardItem> {
    let _clip = ClipboardGuard::open()?;

    let mut entries = Vec::new();
    let mut have_text = false;
    let mut have_image = false;
    let mut have_files = false;

    let count = unsafe { CountClipboardFormats() };
    let mut format = 0;
    for _ in 0..count {
        format = unsafe { EnumClipboardFormats(format) };

        if !have_text && format == CF_UNICODETEXT.0 as u32 {
            if let Some(entry) = read_string() {
                entries.push(entry);
                have_text = true;
            }
        } else if !have_image && is_image_format(format) {
            if let Some(entry) = read_image(format) {
                entries.push(entry);
                have_image = true;
            }
        } else if !have_files && format == CF_HDROP.0 as u32 {
            if let Some(entry) = read_files() {
                entries.push(entry);
                have_files = true;
            }
        }
    }

    if entries.is_empty() {
        log_unsupported_clipboard_formats();
        return None;
    }
    Some(ClipboardItem { entries })
}

pub(crate) fn with_file_names<F>(hdrop: HDROP, mut f: F)
where
    F: FnMut(String),
{
    let file_count = unsafe { DragQueryFileW(hdrop, DRAGDROP_GET_FILES_COUNT, None) };
    for file_index in 0..file_count {
        let filename_length = unsafe { DragQueryFileW(hdrop, file_index, None) } as usize;
        let mut buffer = vec![0u16; filename_length + 1];
        let ret = unsafe { DragQueryFileW(hdrop, file_index, Some(buffer.as_mut_slice())) };
        if ret == 0 {
            log::error!("unable to read file name of dragged file");
            continue;
        }
        match String::from_utf16(&buffer[0..filename_length]) {
            Ok(file_name) => f(file_name),
            Err(e) => log::error!("dragged file name is not UTF-16: {}", e),
        }
    }
}

fn set_clipboard_bytes<T>(data: &[T], format: u32) -> Result<()> {
    unsafe {
        let global = Owned::new(GlobalAlloc(GMEM_MOVEABLE, std::mem::size_of_val(data))?);
        let ptr = GlobalLock(*global);
        anyhow::ensure!(!ptr.is_null(), "GlobalLock returned null");
        std::ptr::copy_nonoverlapping(data.as_ptr(), ptr as _, data.len());
        GlobalUnlock(*global).ok();
        SetClipboardData(format, Some(HANDLE(global.0)))?;
        // SetClipboardData succeeded — the system now owns the memory.
        std::mem::forget(global);
    }
    Ok(())
}

fn get_clipboard_string(format: u32) -> Option<String> {
    let locked = get_clipboard_data(format)?;
    let bytes = locked.as_bytes();
    let words_len = bytes.len() / std::mem::size_of::<u16>();
    if words_len == 0 {
        return Some(String::new());
    }
    let slice = unsafe { std::slice::from_raw_parts(bytes.as_ptr() as *const u16, words_len) };
    let actual_len = slice.iter().position(|&c| c == 0).unwrap_or(words_len);
    Some(String::from_utf16_lossy(&slice[..actual_len]))
}

fn is_image_format(format: u32) -> bool {
    IMAGE_FORMATS_MAP.contains_key(&format) || format == CF_DIB.0 as u32
}

fn write_string(item: &ClipboardString) -> Result<()> {
    // CF_UNICODETEXT is null-terminated, so replace embedded NUL characters with spaces.
    let text = item.text.replace('\0', " ").replace("\r\n", "\n");
    // Windows applications expect CRLF line endings in CF_UNICODETEXT.
    let wide: Vec<u16> = text
        .replace('\n', "\r\n")
        .encode_utf16()
        .chain(Some(0))
        .collect_vec();
    set_clipboard_bytes(&wide, CF_UNICODETEXT.0 as u32)?;

    if let Some(metadata) = item.metadata.as_ref()
        && let Err(e) = write_metadata(&text, metadata)
    {
        log::warn!("Copied the text without its metadata: {e}");
    }
    Ok(())
}

fn write_metadata(text: &str, metadata: &str) -> Result<()> {
    let hash_bytes = ClipboardString::text_hash(text).to_ne_bytes();
    set_clipboard_bytes(&hash_bytes, *CLIPBOARD_HASH_FORMAT)?;

    let wide: Vec<u16> = metadata.encode_utf16().chain(Some(0)).collect_vec();
    set_clipboard_bytes(&wide, *CLIPBOARD_METADATA_FORMAT)
}

fn write_image(item: &Image, has_png: bool) -> Result<bool> {
    let bitmap = plain_bitmap(item.bytes());
    let mut written = false;
    let native_format = match item.format {
        ImageFormat::Svg => Some(*CLIPBOARD_SVG_FORMAT),
        ImageFormat::Gif => Some(*CLIPBOARD_GIF_FORMAT),
        ImageFormat::Png => Some(*CLIPBOARD_PNG_FORMAT),
        ImageFormat::Jpeg => Some(*CLIPBOARD_JPG_FORMAT),
        _ => None,
    };
    if let Some(format) = native_format {
        set_clipboard_bytes(item.bytes(), format)?;
        written = true;
    }

    // Also provide a PNG copy for broad compatibility.
    // SVG can't be rasterized by the image crate, so skip it.
    if item.format != ImageFormat::Svg
        && native_format != Some(*CLIPBOARD_PNG_FORMAT)
        && !(has_png && bitmap.is_some())
    {
        if let Some(png_bytes) = convert_to_png(item.bytes(), item.format) {
            match set_clipboard_bytes(&png_bytes, *CLIPBOARD_PNG_FORMAT) {
                Ok(()) => written = true,
                Err(e) if written => log::warn!("Copied the image without a PNG version: {e}"),
                Err(e) => return Err(e),
            }
        }
    }
    if let Some(bitmap) = bitmap {
        match set_clipboard_bytes(bitmap, CF_DIB.0 as u32) {
            Ok(()) => written = true,
            Err(e) if written || has_png => {
                log::warn!("Copied the image without a bitmap version: {e}")
            }
            Err(e) => return Err(e),
        }
    }
    Ok(written)
}

fn plain_bitmap(file: &[u8]) -> Option<&[u8]> {
    let long = |at: usize| Some(u32::from_le_bytes(file.get(at..at + 4)?.try_into().ok()?));
    let bits = u64::from(long(28)? & 0xffff);
    let row = (u64::from(long(18)?) * bits).div_ceil(32) * 4;
    let rows = u64::from((long(22)? as i32).unsigned_abs());
    let plain = file.starts_with(b"BM")
        && [long(10)?, long(14)?, long(30)?] == [54, 40, 0]
        && matches!(bits, 24 | 32)
        && (1..=file.len().checked_sub(54)? as u64).contains(&row.checked_mul(rows)?);
    plain.then(|| &file[14..])
}

fn convert_to_png(bytes: &[u8], format: ImageFormat) -> Option<Vec<u8>> {
    let img_format = gpui_to_image_format(format)?;
    let image = image::load_from_memory_with_format(bytes, img_format)
        .map_err(|e| log::warn!("Failed to decode image for PNG conversion: {e}"))
        .ok()?;
    let mut buf = Vec::new();
    image
        .write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png)
        .map_err(|e| log::warn!("Failed to encode PNG: {e}"))
        .ok()?;
    Some(buf)
}

fn read_string() -> Option<ClipboardEntry> {
    // Normalize to LF so that apps the same line endings on every platform.
    let text = get_clipboard_string(CF_UNICODETEXT.0 as u32)?.replace("\r\n", "\n");
    let metadata = read_clipboard_metadata(&text);
    Some(ClipboardEntry::String(ClipboardString { text, metadata }))
}

fn read_clipboard_metadata(text: &str) -> Option<String> {
    let locked = get_clipboard_data(*CLIPBOARD_HASH_FORMAT)?;
    let hash_bytes: [u8; 8] = locked.as_bytes().get(..8)?.try_into().ok()?;
    let hash = u64::from_ne_bytes(hash_bytes);
    if hash != ClipboardString::text_hash(text) {
        return None;
    }
    get_clipboard_string(*CLIPBOARD_METADATA_FORMAT)
}

fn read_image(format: u32) -> Option<ClipboardEntry> {
    let locked = get_clipboard_data(format)?;
    let (bytes, image_format) = if format == CF_DIB.0 as u32 {
        (convert_dib_to_bmp(locked.as_bytes())?, ImageFormat::Bmp)
    } else {
        let image_format = *IMAGE_FORMATS_MAP.get(&format)?;
        (locked.as_bytes().to_vec(), image_format)
    };
    let id = hash(&bytes);
    Some(ClipboardEntry::Image(Image {
        format: image_format,
        bytes,
        id,
    }))
}

fn read_files() -> Option<ClipboardEntry> {
    let locked = get_clipboard_data(CF_HDROP.0 as u32)?;
    let hdrop = HDROP(locked.ptr as *mut _);
    let mut filenames = Vec::new();
    with_file_names(hdrop, |name| filenames.push(std::path::PathBuf::from(name)));
    Some(ClipboardEntry::ExternalPaths(ExternalPaths(
        filenames.into(),
    )))
}

/// DIB is BMP without the 14-byte BITMAPFILEHEADER. Prepend one.
fn convert_dib_to_bmp(dib: &[u8]) -> Option<Vec<u8>> {
    if dib.len() < 40 {
        return None;
    }

    let header_size = u32::from_le_bytes(dib[0..4].try_into().ok()?);
    let bit_count = u16::from_le_bytes(dib[14..16].try_into().ok()?);
    let compression = u32::from_le_bytes(dib[16..20].try_into().ok()?);

    let color_table_size = if bit_count <= 8 {
        let colors_used = u32::from_le_bytes(dib[32..36].try_into().ok()?);
        (if colors_used == 0 {
            1u32 << bit_count
        } else {
            colors_used
        })
        .checked_mul(4)?
    } else if compression == 3 {
        12 // BI_BITFIELDS
    } else {
        0
    };

    let pixel_offset = 14u32
        .checked_add(header_size)?
        .checked_add(color_table_size)?;
    let file_size = 14u32.checked_add(u32::try_from(dib.len()).ok()?)?;

    let mut bmp = Vec::with_capacity(file_size as usize);
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&file_size.to_le_bytes());
    bmp.extend_from_slice(&[0u8; 4]); // reserved
    bmp.extend_from_slice(&pixel_offset.to_le_bytes());
    bmp.extend_from_slice(dib);
    Some(bmp)
}

fn log_unsupported_clipboard_formats() {
    let count = unsafe { CountClipboardFormats() };
    let mut format = 0;
    for _ in 0..count {
        format = unsafe { EnumClipboardFormats(format) };
        let mut buffer = [0u16; 64];
        unsafe { GetClipboardFormatNameW(format, &mut buffer) };
        let format_name = String::from_utf16_lossy(&buffer);
        log::warn!(
            "Try to paste with unsupported clipboard format: {}, {}.",
            format,
            format_name
        );
    }
}

fn gpui_to_image_format(value: ImageFormat) -> Option<image::ImageFormat> {
    match value {
        ImageFormat::Png => Some(image::ImageFormat::Png),
        ImageFormat::Jpeg => Some(image::ImageFormat::Jpeg),
        ImageFormat::Webp => Some(image::ImageFormat::WebP),
        ImageFormat::Gif => Some(image::ImageFormat::Gif),
        ImageFormat::Bmp => Some(image::ImageFormat::Bmp),
        ImageFormat::Tiff => Some(image::ImageFormat::Tiff),
        other => {
            log::warn!("No image crate equivalent for format: {other:?}");
            None
        }
    }
}

fn attempt<E>(mut open: impl FnMut() -> Result<(), E>, mut wait: impl FnMut()) -> Result<(), E> {
    for _ in 1..OPEN_ATTEMPTS {
        if open().is_ok() {
            return Ok(());
        }
        wait();
    }
    open()
}

struct ClipboardGuard;

impl ClipboardGuard {
    fn open() -> Option<Self> {
        let opened = attempt(
            || unsafe { OpenClipboard(None) },
            || thread::sleep(OPEN_RETRY_DELAY),
        );
        match opened {
            Ok(()) => Some(Self),
            Err(e) => {
                log::error!("Failed to open clipboard: {e}");
                None
            }
        }
    }
}

impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        if let Err(e) = unsafe { CloseClipboard() } {
            log::error!("Failed to close clipboard: {e}");
        }
    }
}

struct LockedGlobal {
    global: HGLOBAL,
    ptr: *const u8,
    size: usize,
}

impl LockedGlobal {
    fn lock(global: HGLOBAL) -> Option<Self> {
        let size = unsafe { GlobalSize(global) };
        let ptr = unsafe { GlobalLock(global) };
        if ptr.is_null() {
            return None;
        }
        Some(Self {
            global,
            ptr: ptr as *const u8,
            size,
        })
    }

    fn as_bytes(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.ptr, self.size) }
    }
}

impl Drop for LockedGlobal {
    fn drop(&mut self) {
        unsafe { GlobalUnlock(self.global).ok() };
    }
}

#[cfg(test)]
mod tests {
    use super::{OPEN_ATTEMPTS, attempt, convert_dib_to_bmp, plain_bitmap};

    #[test]
    fn a_busy_clipboard_is_tried_until_it_opens_or_the_attempts_run_out() {
        for busy_for in 0..OPEN_ATTEMPTS + 2 {
            let (mut tries, mut waits) = (0, 0);
            let opened = attempt(
                || {
                    tries += 1;
                    if tries > busy_for { Ok(()) } else { Err(tries) }
                },
                || waits += 1,
            );
            let opens = busy_for < OPEN_ATTEMPTS;
            assert_eq!(opened.is_ok(), opens, "busy for {busy_for} tries");
            assert_eq!(tries, (busy_for + 1).min(OPEN_ATTEMPTS));
            assert_eq!(waits, tries - 1, "no wait after the last try");
        }
    }

    fn paletted_dib(header_size: u32, colors_used: u32) -> [u8; 40] {
        let mut dib = [0u8; 40];
        dib[0..4].copy_from_slice(&header_size.to_le_bytes());
        dib[14..16].copy_from_slice(&8u16.to_le_bytes());
        dib[32..36].copy_from_slice(&colors_used.to_le_bytes());
        dib
    }

    #[test]
    fn rejects_overflowing_dib_pixel_offsets() {
        assert!(convert_dib_to_bmp(&paletted_dib(40, u32::MAX)).is_none());
        assert!(convert_dib_to_bmp(&paletted_dib(40, u32::MAX / 4)).is_none());
        assert!(convert_dib_to_bmp(&paletted_dib(u32::MAX, 1)).is_none());
    }

    #[test]
    fn a_valid_dib_points_past_its_palette() {
        let bmp = convert_dib_to_bmp(&paletted_dib(40, 2)).unwrap();
        assert_eq!(&bmp[0..2], b"BM");
        assert_eq!(bmp[2..6], 54u32.to_le_bytes());
        assert_eq!(bmp[10..14], 62u32.to_le_bytes());
    }

    pub(super) fn bitmap_file(width: i32, height: i32) -> Vec<u8> {
        let row = (width.unsigned_abs() as usize * 3).next_multiple_of(4);
        let size = 54 + row * height.unsigned_abs() as usize;
        let mut file: Vec<u8> = (0..size).map(|at| at as u8).collect();
        file[..54].fill(0);
        file[..2].copy_from_slice(b"BM");
        for (at, value) in [(10, 54), (14, 40), (18, width), (22, height)] {
            file[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
        file[26..30].copy_from_slice(&[1, 0, 24, 0]);
        file
    }

    #[test]
    fn only_a_whole_plain_bitmap_file_is_offered_without_its_file_header() {
        for height in [2, -2] {
            let file = bitmap_file(3, height);
            assert_eq!(plain_bitmap(&file), Some(&file[14..]));
            for short in 0..file.len() {
                assert_eq!(plain_bitmap(&file[..short]), None, "{short} bytes");
            }
        }
        let changed = |at: usize, value: u32| {
            let mut file = bitmap_file(3, 2);
            file.resize(400, 0);
            file[at..at + 4].copy_from_slice(&value.to_le_bytes());
            plain_bitmap(&file).is_some()
        };
        assert!(changed(10, 54));
        for (at, value) in [
            (0, 0),
            (10, 138),
            (14, 108),
            (14, 124),
            (18, 0),
            (18, u32::MAX),
            (22, 0),
            (28, 8),
            (30, 3),
        ] {
            assert!(!changed(at, value), "{value} at {at}");
        }
    }
}

#[cfg(test)]
mod native_tests {
    use super::*;
    use std::sync::mpsc::{Sender, channel};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE,
    };

    struct OtherApp {
        let_go: Sender<()>,
        holding: thread::JoinHandle<()>,
    }

    impl OtherApp {
        fn holding_the_clipboard() -> Self {
            let (let_go, told) = channel::<()>();
            let (opened, is_open) = channel();
            let holding = thread::spawn(move || {
                let window = unsafe {
                    CreateWindowExW(
                        WINDOW_EX_STYLE(0),
                        windows::core::w!("STATIC"),
                        None,
                        WINDOW_STYLE(0),
                        0,
                        0,
                        0,
                        0,
                        Some(HWND_MESSAGE),
                        None,
                        None,
                        None,
                    )
                }
                .expect("a window of its own");
                unsafe { OpenClipboard(Some(window)) }.expect("nobody else holds the clipboard");
                opened.send(()).expect("the test waits");
                told.recv().ok();
                unsafe {
                    CloseClipboard().expect("it still held the clipboard");
                    DestroyWindow(window).expect("its window");
                }
            });
            is_open.recv().expect("the other app opened the clipboard");
            Self { let_go, holding }
        }

        fn lets_go(self) {
            drop(self.let_go);
            self.holding.join().expect("the other app closes it");
        }
    }

    fn text(text: &str) -> ClipboardItem {
        ClipboardItem::new_string(text.to_owned())
    }

    #[test]
    #[ignore = "writes the real clipboard, so only CI runs it"]
    fn a_clipboard_another_app_holds_briefly_is_waited_for() {
        let mut other = Some(OtherApp::holding_the_clipboard());
        let opened = attempt(
            || unsafe { OpenClipboard(None) },
            || {
                if let Some(other) = other.take() {
                    other.lets_go();
                }
            },
        );
        assert!(opened.is_ok() && other.is_none(), "it was held at first");
        drop(ClipboardGuard);
    }

    #[test]
    #[ignore = "writes the real clipboard, so only CI runs it"]
    fn a_write_says_so_when_another_app_keeps_the_clipboard() {
        assert!(write_to_clipboard(text("kept")));
        let other = OtherApp::holding_the_clipboard();
        assert!(!write_to_clipboard(text("lost")));
        other.lets_go();
        assert_eq!(read_from_clipboard(), Some(text("kept")));
        assert!(write_to_clipboard(text("copied")));
        assert_eq!(read_from_clipboard(), Some(text("copied")));
    }

    #[test]
    #[ignore = "writes the real clipboard, so only CI runs it"]
    fn an_image_windows_has_no_format_for_is_not_reported_as_written() {
        let image = |format| ClipboardItem::new_image(&Image::from_bytes(format, vec![1, 2, 3]));
        assert!(!write_to_clipboard(image(ImageFormat::Ico)));
        assert!(!write_to_clipboard(image(ImageFormat::Bmp)));
        for format in [ImageFormat::Png, ImageFormat::Svg, ImageFormat::Gif] {
            assert!(write_to_clipboard(image(format)), "{format:?}");
        }
    }

    #[test]
    #[ignore = "writes the real clipboard, so only CI runs it"]
    fn a_picture_with_a_bitmap_is_offered_as_png_first_and_as_a_bitmap() {
        use windows::Win32::{
            Graphics::Gdi::{CreateCompatibleDC, DeleteDC, GetPixel, HGDIOBJ, SelectObject},
            System::Ole::CF_BITMAP,
        };

        let file = super::tests::bitmap_file(3, 2);
        let bitmap = Image::from_bytes(ImageFormat::Bmp, file.clone());
        let broken = Image::from_bytes(ImageFormat::Bmp, b"BM".to_vec());
        let png = Image::from_bytes(ImageFormat::Png, vec![1, 2, 3]);
        let item = |images: &[&Image]| ClipboardItem {
            entries: images
                .iter()
                .map(|image| ClipboardEntry::Image((*image).clone()))
                .collect(),
        };
        let offered = || {
            let _clip = ClipboardGuard::open().expect("nobody else holds the clipboard");
            let dib = get_clipboard_data(CF_DIB.0 as u32)
                .map(|dib| dib.as_bytes()[..file.len() - 14].to_vec());
            (unsafe { EnumClipboardFormats(0) }, dib)
        };

        assert!(write_to_clipboard(item(&[&png, &bitmap])));
        assert_eq!(
            offered(),
            (*CLIPBOARD_PNG_FORMAT, Some(file[14..].to_vec()))
        );
        {
            let _clip = ClipboardGuard::open().expect("nobody else holds the clipboard");
            let old = unsafe { GetClipboardData(CF_BITMAP.0 as u32) }.expect("Windows makes it");
            let pixels = unsafe {
                let canvas = CreateCompatibleDC(None);
                let before = SelectObject(canvas, HGDIOBJ(old.0));
                assert!(!before.is_invalid(), "a bitmap to draw from");
                let pixels: Vec<_> = (0..2)
                    .flat_map(|y| (0..3).map(move |x| (x, y)))
                    .map(|(x, y)| GetPixel(canvas, x, y).0.to_le_bytes())
                    .collect();
                SelectObject(canvas, before);
                assert!(DeleteDC(canvas).as_bool());
                pixels
            };
            let rows = [&file[66..75], &file[54..63]].concat();
            let expected: Vec<_> = rows
                .chunks_exact(3)
                .map(|pixel| [pixel[2], pixel[1], pixel[0], 0])
                .collect();
            assert_eq!(pixels, expected, "the last row of the file is the top one");
        }
        assert_eq!(read_from_clipboard(), Some(item(&[&png])));

        assert!(write_to_clipboard(item(&[&png, &broken])));
        assert_eq!(offered(), (*CLIPBOARD_PNG_FORMAT, None));
        assert_eq!(read_from_clipboard(), Some(item(&[&png])));

        assert!(write_to_clipboard(item(&[&bitmap])));
        assert_eq!(
            offered(),
            (*CLIPBOARD_PNG_FORMAT, Some(file[14..].to_vec()))
        );
        let converted = convert_to_png(&file, ImageFormat::Bmp).expect("a picture");
        let converted = Image::from_bytes(ImageFormat::Png, converted);
        assert_eq!(read_from_clipboard(), Some(item(&[&converted])));
    }

    fn read_raw_clipboard_text() -> Option<String> {
        let _clip = ClipboardGuard::open()?;
        get_clipboard_string(CF_UNICODETEXT.0 as u32)
    }

    #[test]
    #[ignore = "writes the real clipboard, so only CI runs it"]
    fn test_clipboard() {
        let item = ClipboardItem::new_string("你好，我是张小白".to_string());
        write_to_clipboard(item.clone());
        assert_eq!(read_from_clipboard(), Some(item));

        let item = ClipboardItem::new_string("12345".to_string());
        write_to_clipboard(item.clone());
        assert_eq!(read_from_clipboard(), Some(item));

        let item = ClipboardItem::new_string_with_json_metadata("abcdef".to_string(), vec![3, 4]);
        write_to_clipboard(item.clone());
        assert_eq!(read_from_clipboard(), Some(item));

        let item =
            ClipboardItem::new_string_with_json_metadata("before\0after".to_string(), vec![12]);
        write_to_clipboard(item);
        assert_eq!(
            read_from_clipboard(),
            Some(ClipboardItem::new_string_with_json_metadata(
                "before after".to_string(),
                vec![12],
            )),
        );

        let item = ClipboardItem::new_string_with_json_metadata("a\nb\nc".to_string(), vec![5]);
        write_to_clipboard(item.clone());
        assert_eq!(read_raw_clipboard_text().as_deref(), Some("a\r\nb\r\nc"));
        assert_eq!(read_from_clipboard(), Some(item));

        let item =
            ClipboardItem::new_string_with_json_metadata("a\r\nb\nc\rd".to_string(), vec![6]);
        write_to_clipboard(item);
        assert_eq!(read_raw_clipboard_text().as_deref(), Some("a\r\nb\r\nc\rd"));
        assert_eq!(
            read_from_clipboard(),
            Some(ClipboardItem::new_string_with_json_metadata(
                "a\nb\nc\rd".to_string(),
                vec![6],
            )),
        );
    }
}
