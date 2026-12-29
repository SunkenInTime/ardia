use std::sync::Arc;

use gpui::{AppContext as _, Image, ImageFormat, TestAppContext};

use super::support::Browser;
use crate::UiHost;

fn picture(shade: u8) -> Arc<Image> {
    let mut png = Vec::new();
    let pixels = image::RgbaImage::from_pixel(8, 8, image::Rgba([shade, 0, 0, 255]));
    image::DynamicImage::ImageRgba8(pixels)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    Arc::new(Image::from_bytes(ImageFormat::Png, png))
}

fn page_sized(browser: &Browser, cx: &mut TestAppContext) -> Vec<String> {
    let drawn = cx.update_window(browser.handle.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        let half = f32::from(window.viewport_size().width) / 2. * window.scale_factor();
        let scene = window.rendered_scene().flatten_groups();
        let sprites = scene.polychrome_sprites.iter();
        let large = sprites.filter(|s| s.bounds.size.width.0 > half);
        let tiles = large.map(|s| (s.tile.texture_id, s.tile.tile_id));
        tiles.map(|tile| format!("{tile:?}")).collect()
    });
    drawn.expect("the window draws")
}

#[gpui::test]
fn a_window_draws_the_old_greyed_picture_until_the_new_one_is_unpacked(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let holder = browser.active();
    let tab = browser.new_tab(cx, "https://example.com/");
    let mut state = (*browser.state()).clone();
    let mut frozen = (*state.tabs[&tab]).clone();
    frozen.page = ardia_state::pin_share::frozen_on(&frozen, &holder);
    Arc::make_mut(&mut state.tabs).insert(tab, Arc::new(frozen));
    browser.host.store().replace(state);
    let show = |shade| {
        let picture = Some(picture(shade));
        browser.host.stage(|staged| staged.frozen_picture = picture);
    };
    browser.redraw(cx);
    let without = page_sized(&browser, cx);
    let pictures = |cx: &mut TestAppContext| {
        let mut drawn = page_sized(&browser, cx);
        drawn.retain(|tile| !without.contains(tile));
        drawn
    };
    show(1);
    browser.redraw(cx);
    let old = pictures(cx);
    assert_eq!(old.len(), 1, "{old:?}, without a picture: {without:?}");
    show(2);
    assert_eq!(pictures(cx), old, "the new one isn't unpacked yet");
    browser.redraw(cx);
    let new = pictures(cx);
    assert_eq!(new.len(), 1, "{new:?}");
    assert_ne!(new, old);
}
