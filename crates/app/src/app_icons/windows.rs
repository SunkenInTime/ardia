use std::ffi::OsStr;
use std::path::Path;
use std::sync::{Mutex, PoisonError};

use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits,
    GetObjectW, HBITMAP, HDC, ReleaseDC,
};
use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::Shell::{
    ExtractIconExW, SHFILEINFOW, SHGFI_ICON, SHGFI_ICONLOCATION, SHGFI_LARGEICON,
    SHGFI_USEFILEATTRIBUTES, SHGetFileInfoW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, GetIconInfo, HICON, ICONINFO, PrivateExtractIconsW,
};

const LONGEST_PATH: usize = 1024;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn text_of(units: &[u16]) -> Option<String> {
    let end = units
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(units.len());
    (end > 0).then(|| String::from_utf16_lossy(&units[..end]))
}

struct Apartment(bool);

impl Apartment {
    fn enter() -> Self {
        let entered = unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };
        Self(entered >= 0)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

struct Icon(HICON);

impl Drop for Icon {
    fn drop(&mut self) {
        unsafe { DestroyIcon(self.0) };
    }
}

struct Bitmaps(ICONINFO);

impl Drop for Bitmaps {
    fn drop(&mut self) {
        for bitmap in [self.0.hbmColor, self.0.hbmMask] {
            if !bitmap.is_null() {
                unsafe { DeleteObject(bitmap) };
            }
        }
    }
}

fn pixels_of(screen: HDC, bitmap: HBITMAP, width: i32, height: i32) -> Option<Vec<u8>> {
    let mut layout = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..BITMAPINFOHEADER::default()
        },
        ..BITMAPINFO::default()
    };
    let mut pixels = vec![0u8; width as usize * height as usize * 4];
    let lines = unsafe {
        GetDIBits(
            screen,
            bitmap,
            0,
            height as u32,
            pixels.as_mut_ptr().cast(),
            &raw mut layout,
            DIB_RGB_COLORS,
        )
    };
    (lines == height).then_some(pixels)
}

fn shape_from_mask(colors: &mut [u8], mask: Option<Vec<u8>>) {
    if colors.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0) {
        return;
    }
    let mask = mask.unwrap_or_default();
    for (at, pixel) in colors.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        pixel[3] = if mask.get(at * 4).is_some_and(|covered| *covered != 0) {
            0
        } else {
            u8::MAX
        };
    }
}

fn png_of(icon: &Icon) -> Option<Vec<u8>> {
    let mut info = ICONINFO::default();
    if unsafe { GetIconInfo(icon.0, &raw mut info) } == 0 {
        return None;
    }
    let bitmaps = Bitmaps(info);
    if bitmaps.0.hbmColor.is_null() {
        return None;
    }
    let mut size = BITMAP::default();
    unsafe {
        GetObjectW(
            bitmaps.0.hbmColor,
            size_of::<BITMAP>() as i32,
            (&raw mut size).cast(),
        )
    };
    let (width, height) = (size.bmWidth, size.bmHeight);
    if width <= 0 || height <= 0 {
        return None;
    }
    let screen = unsafe { GetDC(std::ptr::null_mut()) };
    let colors = pixels_of(screen, bitmaps.0.hbmColor, width, height);
    let mask = pixels_of(screen, bitmaps.0.hbmMask, width, height);
    unsafe { ReleaseDC(std::ptr::null_mut(), screen) };
    let mut colors = colors?;
    shape_from_mask(&mut colors, mask);
    for pixel in colors.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let image = image::RgbaImage::from_raw(width as u32, height as u32, colors)?;
    let mut png = Vec::new();
    image
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .ok()?;
    Some(png)
}

fn sharp_icon(source: &[u16], index: i32, side: i32) -> Option<Icon> {
    let mut icon: HICON = std::ptr::null_mut();
    let mut id = 0;
    let found = if source.len() <= 260 {
        let mut path = [0u16; 260];
        path[..source.len()].copy_from_slice(source);
        unsafe {
            PrivateExtractIconsW(
                path.as_ptr(),
                index,
                side,
                side,
                &raw mut icon,
                &raw mut id,
                1,
                0,
            )
        }
    } else {
        0
    };
    (found == 1 && !icon.is_null()).then(|| Icon(icon))
}

fn icon_of_its_kind(path: &str, side: i32) -> Option<Icon> {
    let attributes = if Path::new(path).is_dir() {
        FILE_ATTRIBUTE_DIRECTORY
    } else {
        FILE_ATTRIBUTE_NORMAL
    };
    let kind = Path::new(path).extension().and_then(OsStr::to_str);
    let no_real_file = wide(&kind.map_or_else(|| "*".to_owned(), |kind| format!("*.{kind}")));
    let ask = |wanted| {
        let mut info = SHFILEINFOW::default();
        let answered = unsafe {
            SHGetFileInfoW(
                no_real_file.as_ptr(),
                attributes,
                &raw mut info,
                size_of::<SHFILEINFOW>() as u32,
                wanted | SHGFI_USEFILEATTRIBUTES,
            )
        };
        (answered != 0).then_some(info)
    };
    if let Some(info) = ask(SHGFI_ICONLOCATION)
        && let Some(end) = info.szDisplayName.iter().position(|unit| *unit == 0)
        && end > 0
        && let Some(icon) = sharp_icon(&info.szDisplayName[..=end], info.iIcon, side)
    {
        return Some(icon);
    }
    let info = ask(SHGFI_ICON | SHGFI_LARGEICON)?;
    (!info.hIcon.is_null()).then(|| Icon(info.hIcon))
}

static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

pub fn file_icon_png(path: &str, points: f64) -> Option<Vec<u8>> {
    let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let _apartment = Apartment::enter();
    let side = (points * 2.0).round().clamp(16.0, 256.0) as i32;
    if path.to_ascii_lowercase().ends_with(".exe") {
        let source = wide(path);
        if unsafe {
            ExtractIconExW(
                source.as_ptr(),
                -1,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
            )
        } > 0
            && let Some(icon) = sharp_icon(&source, 0, side)
        {
            return png_of(&icon);
        }
    }
    png_of(&icon_of_its_kind(path, side)?)
}

fn program_of(pid: i32) -> Option<String> {
    let process = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION,
            0,
            u32::try_from(pid).ok()?,
        )
    };
    if process.is_null() {
        return None;
    }
    let mut path = [0u16; LONGEST_PATH];
    let mut length = path.len() as u32;
    let read = unsafe {
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            path.as_mut_ptr(),
            &raw mut length,
        )
    };
    unsafe { CloseHandle(process) };
    (read != 0).then(|| String::from_utf16_lossy(&path[..length as usize]))
}

pub(crate) fn running_icon(pid: i32, points: f64) -> Option<Vec<u8>> {
    file_icon_png(&program_of(pid)?, points)
}

fn program_named(bundle: &str) -> Option<&'static str> {
    Some(match bundle {
        "com.google.Chrome" => "chrome.exe",
        "com.microsoft.edgemac" => "msedge.exe",
        "org.mozilla.firefox" => "firefox.exe",
        "com.brave.Browser" => "brave.exe",
        "com.vivaldi.Vivaldi" => "vivaldi.exe",
        "com.operasoftware.Opera" => "opera.exe",
        "app.zen-browser.zen" => "zen.exe",
        _ => return None,
    })
}

fn registered_program(root: HKEY, program: &str) -> Option<String> {
    let key = wide(&format!(
        r"Software\Microsoft\Windows\CurrentVersion\App Paths\{program}"
    ));
    let mut path = [0u16; LONGEST_PATH];
    let mut size = size_of_val(&path) as u32;
    let read = unsafe {
        RegGetValueW(
            root,
            key.as_ptr(),
            std::ptr::null(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            path.as_mut_ptr().cast(),
            &raw mut size,
        )
    };
    let path = (read == 0).then(|| text_of(&path)).flatten()?;
    let path = path.trim_matches('"').to_owned();
    Path::new(&path).is_file().then_some(path)
}

pub(crate) fn app_path(bundle: &str) -> Option<String> {
    let program = program_named(bundle)?;
    [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE]
        .into_iter()
        .find_map(|root| registered_program(root, program))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decoded(png: Vec<u8>) -> image::RgbaImage {
        image::load_from_memory_with_format(&png, image::ImageFormat::Png)
            .unwrap()
            .to_rgba8()
    }

    fn system(program: &str) -> String {
        format!(
            r"{}\System32\{program}",
            std::env::var("SystemRoot").unwrap()
        )
    }

    #[test]
    fn a_program_shows_its_own_icon_at_the_size_asked_for() {
        let icon = decoded(file_icon_png(&system("notepad.exe"), 16.0).unwrap());
        assert_eq!(icon.dimensions(), (32, 32));
        assert!(icon.pixels().any(|pixel| pixel[3] == u8::MAX));
        assert!(icon.pixels().any(|pixel| pixel[3] == 0));
    }

    #[test]
    fn a_file_that_is_still_downloading_shows_the_icon_of_its_kind() {
        let text = file_icon_png(r"C:\not here\notes.txt", 16.0).unwrap();
        let archive = file_icon_png(r"C:\not here\photos.zip", 16.0).unwrap();
        assert_ne!(text, archive);
        assert!(decoded(text).pixels().any(|pixel| pixel[3] != 0));
    }

    #[test]
    fn a_downloaded_shortcut_never_picks_its_own_icon() {
        let folder = tempfile::tempdir().unwrap();
        let shortcut = folder.path().join("offer.url");
        std::fs::write(
            &shortcut,
            format!(
                "[InternetShortcut]\r\nURL=https://example.com/\r\nIconFile={}\r\nIconIndex=0\r\n",
                system("notepad.exe")
            ),
        )
        .unwrap();
        assert_eq!(
            file_icon_png(shortcut.to_str().unwrap(), 16.0).unwrap(),
            file_icon_png(r"C:\not here\offer.url", 16.0).unwrap()
        );
    }

    #[test]
    fn a_running_program_shows_its_own_icon_and_a_missing_one_none() {
        assert!(running_icon(std::process::id() as i32, 16.0).is_some());
        assert_eq!(running_icon(-1, 16.0), None);
        assert_eq!(app_path("com.example.Nothing"), None);
    }

    #[test]
    fn an_icon_without_transparency_takes_its_shape_from_its_mask() {
        let mut colors = vec![1, 2, 3, 0, 4, 5, 6, 0];
        shape_from_mask(&mut colors, Some(vec![255, 255, 255, 0, 0, 0, 0, 0]));
        assert_eq!(colors, [1, 2, 3, 0, 4, 5, 6, 255]);
        let mut soft = vec![1, 2, 3, 9, 4, 5, 6, 0];
        shape_from_mask(&mut soft, None);
        assert_eq!(soft, [1, 2, 3, 9, 4, 5, 6, 0]);
    }
}
