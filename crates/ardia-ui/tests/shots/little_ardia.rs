use super::*;

pub(super) fn little_shot(url: &str) -> Shot {
    let mut cx = headless();
    let host = MockUiHost::fresh();
    let window = host
        .open_window(WindowKind::LittleArdia, Some(url))
        .expect("a Little Ardia window");
    let shared: Arc<dyn UiHost> = host.clone();
    let handle = cx
        .update(|cx| {
            ardia_ui::open_little_ardia_window(
                shared,
                OpenWindowTarget {
                    window_id: window.clone(),
                    ..OpenWindowTarget::default()
                },
                cx,
            )
        })
        .expect("Little Ardia opens");
    let mut shot = Shot::of(cx, host, window, handle);
    shot.settle();
    shot
}

struct Reel {
    name: &'static str,
    n: usize,
    width: u32,
    height: u32,
    pointer: Point<Pixels>,
    cursor: Vec<String>,
}

impl Reel {
    fn frames(&mut self, shot: &mut Shot, count: usize) {
        for _ in 0..count {
            ardia_ui::sidebar::motion_clock::advance(FRAME);
            shot.cx.advance_clock(FRAME);
            shot.film_frame(self.name, self.n, self.width, self.height);
            self.cursor.push(format!(
                "{} {} {}",
                self.n,
                f32::from(self.pointer.x),
                f32::from(self.pointer.y)
            ));
            self.n += 1;
        }
    }

    fn glide(&mut self, shot: &mut Shot, to: Point<Pixels>, count: usize) {
        let from = self.pointer;
        for step in 1..=count {
            let t = step as f32 / count as f32;
            let eased = 1.0 - (1.0 - t) * (1.0 - t);
            self.pointer = gpui::point(
                from.x + (to.x - from.x) * eased,
                from.y + (to.y - from.y) * eased,
            );
            mouse(
                shot,
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: self.pointer,
                    pressed_button: None,
                    modifiers: Modifiers::none(),
                }),
            );
            self.frames(shot, 1);
        }
    }

    fn click(&mut self, shot: &mut Shot) {
        let at = self.pointer;
        mouse(
            shot,
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position: at,
                modifiers: Modifiers::none(),
                click_count: 1,
                first_mouse: false,
            }),
        );
        self.frames(shot, 3);
        mouse(
            shot,
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position: at,
                modifiers: Modifiers::none(),
                click_count: 1,
            }),
        );
        self.frames(shot, 1);
    }
}

pub(super) fn film_an_app_link_prompt_in_little_ardia() {
    use ardia_ui::site::SitePage;
    use ardia_ui::site::model::ExternalAppAsk;
    let mut shot = little_shot("https://music.example/album/42");
    let tab = shot
        .host
        .store()
        .snapshot()
        .active_tab(shot.window.as_str())
        .map(|tab| tab.id.clone())
        .expect("Little Ardia's tab");
    let (width, height) = shot
        .cx
        .update_window(shot.handle, |_, window, _| {
            let size = window.viewport_size();
            (f32::from(size.width) as u32, f32::from(size.height) as u32)
        })
        .expect("the window is open");
    let card = drawn_now(&mut shot, "little-ardia-card").expect("the page card");
    let link = gpui::point(
        card.left() + card.size.width * 0.5,
        card.top() + card.size.height * 0.55,
    );
    let mut reel = Reel {
        name: "little-ardia-app-link",
        n: 0,
        width,
        height,
        pointer: gpui::point(
            card.left() + card.size.width * 0.7,
            card.top() + card.size.height * 0.8,
        ),
        cursor: Vec::new(),
    };
    let ask = |shot: &mut Shot, id: &str| {
        shot.host.set_site_page(
            tab.clone(),
            Some(SitePage {
                external_app: Some(ExternalAppAsk {
                    id: id.into(),
                    title: "Open \u{201c}Music\u{201d}?".into(),
                    message: Some("music.example wants to open this application.".into()),
                    remember: Some("Always allow music.example to open links of this type".into()),
                    ..ExternalAppAsk::default()
                }),
                ..SitePage::default()
            }),
        );
        shot.host
            .signal()
            .emit(ardia_ui::host_data::HostTopics::SITE);
    };
    let answer = |shot: &mut Shot, reel: &mut Reel, button: &str| {
        let Some(bounds) = drawn_now(shot, button) else {
            eprintln!("{button} is not drawn in Little Ardia");
            reel.frames(shot, 40);
            return;
        };
        reel.glide(shot, bounds.center(), 24);
        reel.frames(shot, 10);
        reel.click(shot);
        shot.host.set_site_page(tab.clone(), None);
        shot.host
            .signal()
            .emit(ardia_ui::host_data::HostTopics::SITE);
    };
    reel.frames(&mut shot, 20);
    reel.glide(&mut shot, link, 20);
    reel.frames(&mut shot, 6);
    reel.click(&mut shot);
    ask(&mut shot, "x-cancel");
    reel.frames(&mut shot, 75);
    answer(&mut shot, &mut reel, "external-app-cancel");
    reel.frames(&mut shot, 40);
    reel.glide(&mut shot, link, 24);
    reel.frames(&mut shot, 6);
    reel.click(&mut shot);
    ask(&mut shot, "x-open");
    reel.frames(&mut shot, 75);
    answer(&mut shot, &mut reel, "external-app-open");
    reel.frames(&mut shot, 45);
    let path = shots_dir().join(format!("{}-{}-cursor.txt", reel.name, shot_label()));
    std::fs::write(&path, reel.cursor.join("\n")).expect("the cursor track is written");
    eprintln!("wrote {} frames and {}", reel.n, path.display());
}
