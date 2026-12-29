use std::sync::Arc;

use ardia_state::model::PageKind;
use ardia_state::tabs::Tab;
use ardia_state::{Action, TabId};
use gpui::{AnyElement, App, Image, ObjectFit, Window, div, img, prelude::*};

use crate::msg::Msg;
use crate::primitives::controls::PushButton;
use crate::window::chrome::Chrome;
use crate::window::layout::Rect;
use crate::window::page_overlays::window_colors;
use crate::window::place_at::PlaceAt;

pub const BRING_HERE_LABEL: &str = "Bring this tab to this window";

pub fn is_frozen(tab: &Tab) -> bool {
    matches!(tab.page.kind, PageKind::Frozen { .. })
}

pub fn drawn_by_ardia(tab: &Tab) -> bool {
    is_frozen(tab) || crate::pages::InternalPage::of(&tab.url).is_some()
}

fn still(picture: Option<Arc<Image>>) -> Option<AnyElement> {
    picture.map(|image| {
        let id = image.id;
        img(image)
            .absolute()
            .inset_0()
            .size_full()
            .object_fit(ObjectFit::Cover)
            .debug_selector(move || format!("ardia.pagePicture:{id}"))
            .into_any_element()
    })
}

#[derive(IntoElement)]
struct LastDrawable(TabId, Arc<Image>);

impl RenderOnce for LastDrawable {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let LastDrawable(tab, picture) = self;
        let drawable = picture.clone().use_render_image(window, cx).is_some();
        let last = window.use_keyed_state(tab.to_string(), cx, |_, _| picture.clone());
        if drawable {
            last.update(cx, |last, _| *last = picture);
        }
        let last = Arc::clone(last.read(cx));
        div().size_full().children(still(Some(last)))
    }
}

pub fn frozen_page(c: &Chrome, tab: &TabId, picture: Option<Arc<Image>>) -> AnyElement {
    let wash = window_colors(c.look.dark).frozen_wash;
    let tab = tab.clone();
    let picture = picture.map(|picture| LastDrawable(tab.clone(), picture));
    let selector = format!("frozen-page:{tab}");
    PushButton::surface(
        "frozen-page",
        BRING_HERE_LABEL,
        c.emit.click(Msg::Store(Action::ActivateTab { tab })),
    )
    .debug_selector(move || selector)
    .absolute()
    .inset_0()
    .size_full()
    .overflow_hidden()
    .children(picture)
    .child(div().absolute().inset_0().bg(wash))
    .into_any_element()
}

pub fn bridge_layer(c: &Chrome, page: Rect, picture: Arc<Image>) -> AnyElement {
    let wash = window_colors(c.look.dark).frozen_wash;
    div()
        .place_at(page)
        .overflow_hidden()
        .debug_selector(|| "frozen-bridge".into())
        .child(crate::primitives::plugin_surface::rounded_clip_frame(
            c.layout.corners_in_window(page),
            div()
                .size_full()
                .relative()
                .children(still(Some(picture)))
                .child(div().absolute().inset_0().bg(wash))
                .into_any_element(),
        ))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use gpui::{AnyWindowHandle, Context, ImageFormat, Render, TestAppContext, px};

    use super::*;

    struct Probe {
        tab: &'static str,
        picture: Option<Arc<Image>>,
    }

    impl Render for Probe {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let picture = self.picture.clone();
            let last = picture.map(|picture| LastDrawable(TabId::new(self.tab), picture));
            div().size(px(64.)).children(last)
        }
    }

    fn picture(shade: u8) -> Arc<Image> {
        let mut png = Vec::new();
        let pixels = image::RgbaImage::from_pixel(2, 2, image::Rgba([shade, 0, 0, 255]));
        image::DynamicImage::ImageRgba8(pixels)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        Arc::new(Image::from_bytes(ImageFormat::Png, png))
    }

    struct Shown<'a> {
        window: gpui::WindowHandle<Probe>,
        cx: &'a mut TestAppContext,
    }

    impl Shown<'_> {
        fn drawn(&mut self) -> Vec<String> {
            let window: AnyWindowHandle = self.window.into();
            let drawn = self.cx.update_window(window, |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
                let sprites = window.rendered_scene().polychrome_sprites.iter();
                let tiles = sprites.map(|s| (s.tile.texture_id, s.tile.tile_id));
                tiles.map(|tile| format!("{tile:?}")).collect()
            });
            drawn.unwrap()
        }

        fn unpacked(&mut self) -> Vec<String> {
            self.drawn();
            self.cx.run_until_parked();
            self.drawn();
            self.drawn()
        }

        fn show(&mut self, tab: &'static str, picture: Option<Arc<Image>>) {
            let next = Probe { tab, picture };
            let shown = self.window.update(self.cx, |probe, _, _| *probe = next);
            shown.unwrap();
        }

        fn loads(&mut self) -> u64 {
            let read = |_: &mut Probe, window: &mut Window, _: &mut Context<Probe>| {
                window.pending_asset_loads()
            };
            self.window.update(self.cx, read).unwrap()
        }

        fn keeps(&self, picture: Arc<Image>) -> bool {
            self.cx.read(|cx| picture.is_asset_cached(cx))
        }
    }

    fn open(cx: &mut TestAppContext) -> Shown<'_> {
        let picture = Some(picture(1));
        let window = cx.add_window(|_, _| Probe { tab: "a", picture });
        Shown { window, cx }
    }

    #[gpui::test]
    fn the_old_picture_is_drawn_until_the_new_one_can_be(cx: &mut TestAppContext) {
        let mut it = open(cx);
        let old = it.unpacked();
        assert_eq!(old.len(), 1);
        it.show("a", Some(picture(2)));
        assert_eq!(it.drawn(), old, "the new one isn't unpacked yet");
        let new = it.unpacked();
        assert_eq!(new.len(), 1);
        assert_ne!(new, old);
        assert!(!it.keeps(picture(1)), "the old one is let go");
    }

    #[gpui::test]
    fn another_tab_never_shows_the_picture_of_the_one_before(cx: &mut TestAppContext) {
        let mut it = open(cx);
        assert_eq!(it.unpacked().len(), 1);
        it.show("b", Some(picture(2)));
        assert_eq!(it.drawn().len(), 0, "nothing until its own is there");
        assert_eq!(it.unpacked().len(), 1);
        it.show("b", None);
        assert_eq!(it.drawn().len(), 0);
        it.show("b", Some(picture(3)));
        assert_eq!(it.drawn().len(), 0, "what was gone stays gone");
    }

    #[gpui::test]
    fn a_picture_that_cannot_be_unpacked_leaves_the_old_one(cx: &mut TestAppContext) {
        let mut it = open(cx);
        let old = it.unpacked();
        let broken = Image::from_bytes(ImageFormat::Png, vec![0x89, b'P', b'N', b'G']);
        it.show("a", Some(Arc::new(broken)));
        assert_eq!(it.unpacked(), old);
        let before = it.loads();
        for _ in 0..3 {
            assert_eq!(it.unpacked(), old);
        }
        assert_eq!(it.loads(), before, "it isn't tried again");
    }

    #[gpui::test]
    fn old_pictures_are_let_go(cx: &mut TestAppContext) {
        let mut it = open(cx);
        it.unpacked();
        for shade in 2..60 {
            it.show("a", Some(picture(shade)));
            assert_eq!(it.unpacked().len(), 1);
            let kept = (1..=shade).filter(|&shade| it.keeps(picture(shade)));
            assert_eq!(kept.collect::<Vec<_>>(), [shade]);
        }
    }
}
