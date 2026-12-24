use std::sync::Arc;

use ardia_state::{Action, PageUpdate, TabId};
use ardia_theme::icon_theme::{IconPixels, classify_icon};
use ardia_ui::primitives::favicon::favicon_from_rgba;
use ardia_ui::{MockUiHost, UiHost};

pub struct Site {
    pub key: &'static str,
    pub title: &'static str,
    pub url: &'static str,
    icon: &'static [u8],
}

pub fn dress(host: &MockUiHost, tab: TabId, key: &str, png: &[u8]) {
    let icon = image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .expect("site icon")
        .into_rgba8();
    let theme = classify_icon(IconPixels {
        width: icon.width() as usize,
        height: icon.height() as usize,
        rgba: icon.as_raw(),
    });
    let image = favicon_from_rgba(icon);
    host.set_favicon_image(key, Arc::clone(&image));
    host.set_page_favicon(key, image);
    host.dispatch(Action::UpdatePage {
        tab,
        update: PageUpdate {
            favicon: Some(Some(key.into())),
            icon_theme: Some(Some(theme)),
            loading: Some(false),
            ..Default::default()
        },
    });
}

impl Site {
    pub(crate) fn load(&self, host: &MockUiHost, tab: TabId) {
        dress(host, tab.clone(), self.url, self.icon);
        host.dispatch(Action::UpdatePage {
            tab,
            update: PageUpdate {
                title: Some(self.title.into()),
                ..Default::default()
            },
        });
    }
}

macro_rules! sites {
    ($($name:ident: ($title:literal, $url:literal, $key:literal $(, $icon:literal)?)),+ $(,)?) => {
        $(
            pub(super) const $name: &Site = &Site {
                key: $key,
                title: $title,
                url: $url,
                icon: sites!(@icon $key $(, $icon)?),
            };
        )+
        pub const SITES: &[&Site] = &[$($name),+];
    };
    (@icon $key:literal, $icon:literal) => {
        sites!(@icon $icon)
    };
    (@icon $icon:literal) => {
        include_bytes!(concat!("../../assets/favicons/", $icon, ".png"))
    };
}

sites! {
    ARDIA: ("Ardia – Room to browse", "https://ardia.dev/", "ardia"),
    X: ("NASA (@NASA) / X", "https://x.com/NASA", "x"),
    YOUTUBE: ("Blender Studio – YouTube", "https://www.youtube.com/@BlenderStudio/videos", "youtube"),
    INSTAGRAM: ("NASA (@nasa) • Instagram", "https://www.instagram.com/nasa/", "instagram"),
    GUIDE: ("Kinkaku-ji – Wikipedia", "https://en.wikipedia.org/wiki/Kinkaku-ji", "guide", "wikipedia"),
    MAP: ("Kinkaku-ji – Google Maps", "https://www.google.com/maps?q=Kinkaku-ji,+Kyoto&z=14&output=embed", "map", "maps"),
    INARI: ("Fushimi Inari-taisha – Wikipedia", "https://en.wikipedia.org/wiki/Fushimi_Inari-taisha", "inari", "wikipedia"),
    FILM: ("Spirited Away – Wikipedia", "https://en.wikipedia.org/wiki/Spirited_Away", "film", "wikipedia"),
    VIDEO: ("Big Buck Bunny – YouTube", "https://www.youtube.com/embed/aqz-KE-bpKQ", "video", "youtube"),
    PHOTOS: ("NASA (@nasa) • Instagram", "https://www.instagram.com/nasa/embed/", "photos", "instagram"),
    MUSIC: ("Deep Focus – Spotify", "https://open.spotify.com/embed/playlist/37i9dQZF1DWZeKCadgRdKQ", "music", "spotify"),
    EXCALIDRAW: ("Excalidraw", "https://excalidraw.com/", "excalidraw"),
    CANIUSE: ("Can I use…", "https://caniuse.com/", "caniuse"),
    TYPESCRIPT: ("TypeScript Documentation", "https://www.typescriptlang.org/docs/", "typescript"),
    TAILWIND: ("Installing Tailwind CSS", "https://tailwindcss.com/docs/installation/using-vite", "tailwind"),
    KYOTO: ("Kyoto – Google Maps", "https://www.google.com/maps/place/Kyoto/", "maps"),
    AIRBNB: ("Kyoto stays – Airbnb", "https://www.airbnb.com/s/Kyoto--Japan/homes", "airbnb"),
    SPIRITED_AWAY: ("Spirited Away (2001) — TMDB", "https://www.themoviedb.org/movie/129", "tmdb"),
    GHIBLI: ("Studio Ghibli – Wikipedia", "https://en.wikipedia.org/wiki/Studio_Ghibli", "wikipedia"),
    SPOTIFY: ("Deep Focus | Spotify Playlist", "https://open.spotify.com/playlist/37i9dQZF1DWZeKCadgRdKQ", "spotify"),
    HACKER_NEWS: ("Hacker News", "https://news.ycombinator.com/", "hackernews"),
    GITHUB: ("ardia-browser/ardia · GitHub", "https://github.com/ardia-browser/ardia", "github"),
    MDN: ("MDN Web Docs", "https://developer.mozilla.org/en-US/", "mdn"),
    RUST: ("Rust Programming Language", "https://rust-lang.org/", "rust"),
    WEBGPU: ("WebGPU API | MDN", "https://developer.mozilla.org/en-US/docs/Web/API/WebGPU_API", "webgpu", "mdn"),
    VITE: ("Getting Started | Vite", "https://vite.dev/guide/", "vite"),
    REACT: ("Quick Start – React", "https://react.dev/learn", "react"),
}
