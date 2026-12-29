use std::ffi::c_void;

use image::{ImageFormat, RgbaImage};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};

type Ref = *const c_void;

#[repr(C)]
struct DictionaryCallBacks {
    _private: [u8; 0],
}

const NUMBER_SINT64: isize = 4;
const ALPHA_PREMULTIPLIED_LAST: u32 = 1;
const BYTE_ORDER_32_BIG: u32 = 4 << 12;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFTypeDictionaryKeyCallBacks: DictionaryCallBacks;
    static kCFTypeDictionaryValueCallBacks: DictionaryCallBacks;
    static kCFBooleanTrue: Ref;
    static kCFBooleanFalse: Ref;
    fn CFDataCreate(allocator: Ref, bytes: *const u8, length: isize) -> Ref;
    fn CFDictionaryCreate(
        allocator: Ref,
        keys: *const Ref,
        values: *const Ref,
        count: isize,
        key_callbacks: *const DictionaryCallBacks,
        value_callbacks: *const DictionaryCallBacks,
    ) -> Ref;
    fn CFDictionaryGetValue(dictionary: Ref, key: Ref) -> Ref;
    fn CFNumberCreate(allocator: Ref, kind: isize, value: *const c_void) -> Ref;
    fn CFNumberGetValue(number: Ref, kind: isize, value: *mut c_void) -> u8;
    fn CFRelease(object: Ref);
}

#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    static kCGImageSourceShouldCache: Ref;
    static kCGImageSourceCreateThumbnailFromImageAlways: Ref;
    static kCGImageSourceCreateThumbnailWithTransform: Ref;
    static kCGImageSourceThumbnailMaxPixelSize: Ref;
    static kCGImagePropertyPixelWidth: Ref;
    static kCGImagePropertyPixelHeight: Ref;
    fn CGImageSourceCreateWithData(data: Ref, options: Ref) -> Ref;
    fn CGImageSourceGetCount(source: Ref) -> usize;
    fn CGImageSourceCopyPropertiesAtIndex(source: Ref, index: usize, options: Ref) -> Ref;
    fn CGImageSourceCreateThumbnailAtIndex(source: Ref, index: usize, options: Ref) -> Ref;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGImageGetWidth(image: Ref) -> usize;
    fn CGImageGetHeight(image: Ref) -> usize;
    fn CGColorSpaceCreateDeviceRGB() -> Ref;
    fn CGBitmapContextCreate(
        data: *mut c_void,
        width: usize,
        height: usize,
        bits_per_component: usize,
        bytes_per_row: usize,
        space: Ref,
        bitmap_info: u32,
    ) -> Ref;
    fn CGContextDrawImage(context: Ref, rect: CGRect, image: Ref);
}

struct Owned(Ref);

impl Owned {
    fn new(object: Ref) -> Option<Self> {
        (!object.is_null()).then(|| Self(object))
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0) };
    }
}

fn dictionary(pairs: &[(Ref, Ref)]) -> Option<Owned> {
    let keys: Vec<Ref> = pairs.iter().map(|(key, _)| *key).collect();
    let values: Vec<Ref> = pairs.iter().map(|(_, value)| *value).collect();
    Owned::new(unsafe {
        CFDictionaryCreate(
            std::ptr::null(),
            keys.as_ptr(),
            values.as_ptr(),
            pairs.len() as isize,
            &raw const kCFTypeDictionaryKeyCallBacks,
            &raw const kCFTypeDictionaryValueCallBacks,
        )
    })
}

fn number_of(dictionary: Ref, key: Ref) -> Option<u32> {
    let number = unsafe { CFDictionaryGetValue(dictionary, key) };
    if number.is_null() {
        return None;
    }
    let mut value: i64 = 0;
    let read =
        unsafe { CFNumberGetValue(number, NUMBER_SINT64, (&raw mut value).cast::<c_void>()) };
    (read != 0).then(|| u32::try_from(value).ok()).flatten()
}

pub(super) fn check_frames(_: &[u8], _: ImageFormat, _: u32, _: u32) -> Option<()> {
    Some(())
}

pub fn thumbnail(bytes: &[u8], max_side: u32) -> Option<RgbaImage> {
    let length = isize::try_from(bytes.len()).ok()?;
    let data = Owned::new(unsafe { CFDataCreate(std::ptr::null(), bytes.as_ptr(), length) })?;
    let lazy = dictionary(&[(unsafe { kCGImageSourceShouldCache }, unsafe {
        kCFBooleanFalse
    })])?;
    let source = Owned::new(unsafe { CGImageSourceCreateWithData(data.0, lazy.0) })?;
    if unsafe { CGImageSourceGetCount(source.0) } == 0 {
        return None;
    }
    let properties =
        Owned::new(unsafe { CGImageSourceCopyPropertiesAtIndex(source.0, 0, lazy.0) })?;
    let width = number_of(properties.0, unsafe { kCGImagePropertyPixelWidth })?;
    let height = number_of(properties.0, unsafe { kCGImagePropertyPixelHeight })?;
    if !super::fits_source(width, height) {
        return super::over_budget();
    }
    let side = i64::from(max_side);
    let side_number = Owned::new(unsafe {
        CFNumberCreate(
            std::ptr::null(),
            NUMBER_SINT64,
            (&raw const side).cast::<c_void>(),
        )
    })?;
    let options = dictionary(&[
        (unsafe { kCGImageSourceShouldCache }, unsafe {
            kCFBooleanFalse
        }),
        (
            unsafe { kCGImageSourceCreateThumbnailFromImageAlways },
            unsafe { kCFBooleanTrue },
        ),
        (
            unsafe { kCGImageSourceCreateThumbnailWithTransform },
            unsafe { kCFBooleanTrue },
        ),
        (
            unsafe { kCGImageSourceThumbnailMaxPixelSize },
            side_number.0,
        ),
    ])?;
    let image = Owned::new(unsafe { CGImageSourceCreateThumbnailAtIndex(source.0, 0, options.0) })?;
    let out_width = unsafe { CGImageGetWidth(image.0) };
    let out_height = unsafe { CGImageGetHeight(image.0) };
    let limit = max_side as usize;
    if out_width == 0 || out_height == 0 || out_width > limit || out_height > limit {
        return None;
    }
    let mut pixels = vec![0u8; out_width * out_height * 4];
    let space = Owned::new(unsafe { CGColorSpaceCreateDeviceRGB() })?;
    let context = Owned::new(unsafe {
        CGBitmapContextCreate(
            pixels.as_mut_ptr().cast::<c_void>(),
            out_width,
            out_height,
            8,
            out_width * 4,
            space.0,
            ALPHA_PREMULTIPLIED_LAST | BYTE_ORDER_32_BIG,
        )
    })?;
    let rect = CGRect {
        origin: CGPoint { x: 0.0, y: 0.0 },
        size: CGSize {
            width: out_width as f64,
            height: out_height as f64,
        },
    };
    unsafe { CGContextDrawImage(context.0, rect, image.0) };
    drop(context);
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let alpha = u32::from(pixel[3]);
        if alpha != 0 && alpha != 255 {
            for channel in &mut pixel[..3] {
                *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
    RgbaImage::from_raw(out_width as u32, out_height as u32, pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_null_from_image_io_is_never_released() {
        assert!(Owned::new(std::ptr::null()).is_none());
    }
}
