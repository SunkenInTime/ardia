use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use base64::Engine as _;
use engine::{CapturedImage, Reply};
use serde_json::json;

use crate::capture::full_page::{BitmapTurn, decoded, picture_text};
use crate::capture::{ImageCopy, PagePicture};

const CHILD: &str = "ARDIA_TEST_CAPTURE_MEMORY";
const NAME: &str = "platform::backend::capture_memory_tests::little_memory_costs_a_capture_its_bitmap_and_nothing_else";
const MB: usize = 1 << 20;
static LEFT_OUT: AtomicUsize = AtomicUsize::new(0);

struct CountsLeftOut;

impl log::Log for CountsLeftOut {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }

    fn log(&self, record: &log::Record) {
        let said = record.args().to_string();
        LEFT_OUT.fetch_add(said.contains("without a bitmap").into(), Relaxed);
    }

    fn flush(&self) {}
}

#[test]
fn little_memory_costs_a_capture_its_bitmap_and_nothing_else() {
    if std::env::var_os(CHILD).is_some() {
        return copy_with_little_memory();
    }
    let ran = std::process::Command::new(std::env::current_exe().expect("this test"))
        .args([NAME, "--exact", "--test-threads=1"])
        .env(CHILD, "1")
        .env("MALLOC_MMAP_THRESHOLD_", "131072")
        .env("MALLOC_ARENA_MAX", "1")
        .output()
        .expect("a second run of this test");
    let said = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let (out, err) = (said(&ran.stdout), said(&ran.stderr));
    assert!(ran.status.success(), "{}: {out}{err}", ran.status);
    assert!(out.contains("1 passed"), "{out}");
}

fn copy_with_little_memory() {
    log::set_logger(&CountsLeftOut).expect("no other logger");
    log::set_max_level(log::LevelFilter::Warn);
    let png = noise(1024, 2048);
    assert!((6 * MB..7 * MB).contains(&png.len()), "{}", png.len());

    let reply = json!({ "data": base64::engine::general_purpose::STANDARD.encode(&png) });
    let rooms = (2 * MB..24 * MB).step_by(MB / 2);
    let mut ends = Vec::new();
    for room in rooms.chain((248 * MB..312 * MB).step_by(4 * MB)) {
        let said = LEFT_OUT.load(Relaxed);
        let reply = reply.clone();
        let end = limited(room, || capture(reply));
        let left_out = matches!(end, End::Refused | End::Picture);
        assert_eq!(
            LEFT_OUT.load(Relaxed) - said,
            usize::from(left_out),
            "{room}"
        );
        ends.push(end);
    }
    assert!(ends.is_sorted(), "{ends:?}");
    ends.dedup();
    assert_eq!(
        ends,
        [End::NoRoom, End::Refused, End::Picture, End::WithBitmap]
    );
}

#[derive(Debug, PartialEq, PartialOrd)]
enum End {
    NoRoom,
    Refused,
    Picture,
    WithBitmap,
}

fn capture(reply: serde_json::Value) -> End {
    let text = picture_text(reply).expect("the text of the picture");
    let Some(PagePicture { png, bitmap }) = decoded(text, Some(BitmapTurn::wait())) else {
        return End::NoRoom;
    };
    let running = std::sync::Arc::new(());
    let copy = ImageCopy {
        image: CapturedImage {
            width: 1024,
            height: 2048,
            png,
            copied: false,
        },
        bitmap,
        wanted: std::sync::Arc::downgrade(&running),
        answer: Reply::channel().0,
    };
    let mut end = End::Refused;
    copy.write(|item, done| {
        let mut native = Vec::new();
        let written = item.entries.iter().all(|entry| {
            let gpui::ClipboardEntry::Image(image) = entry else {
                panic!("only pictures are copied, not {entry:?}");
            };
            let mut bytes: Vec<u8> = Vec::new();
            let fits = bytes.try_reserve_exact(image.bytes.len()).is_ok();
            native.push(bytes);
            fits
        });
        let both = item.entries.len() == 2;
        assert!(written || !both, "the bitmap leaves room for every copy");
        if written {
            end = if both { End::WithBitmap } else { End::Picture };
        }
        done(written);
    });
    end
}

fn noise(width: u32, height: u32) -> Vec<u8> {
    let mut state = 1u32;
    let pixels: Vec<u8> = std::iter::repeat_with(|| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state as u8
    })
    .take((width * height * 3) as usize)
    .collect();
    let mut png = Vec::new();
    image::ImageEncoder::write_image(
        image::codecs::png::PngEncoder::new(&mut png),
        &pixels,
        width,
        height,
        image::ExtendedColorType::Rgb8,
    )
    .expect("encoded");
    png
}

fn limited<R>(room: usize, run: impl FnOnce() -> R) -> R {
    let sizes =
        String::from_utf8(std::fs::read("/proc/self/statm").expect("the size of this process"))
            .expect("numbers");
    let pages: usize = sizes.split(' ').next().unwrap().parse().expect("pages");
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as usize;
    let mut whole = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    assert_eq!(unsafe { libc::getrlimit(libc::RLIMIT_AS, &mut whole) }, 0);
    let small = libc::rlimit {
        rlim_cur: (pages * page + room) as libc::rlim_t,
        rlim_max: whole.rlim_max,
    };
    assert_eq!(unsafe { libc::setrlimit(libc::RLIMIT_AS, &small) }, 0);
    let result = run();
    assert_eq!(unsafe { libc::setrlimit(libc::RLIMIT_AS, &whole) }, 0);
    result
}
