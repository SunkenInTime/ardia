use super::*;

pub(super) fn shoot_the_copy_url_hint_after_copying_the_address() {
    let layouts = [
        ("toolbar", None, "toolbar"),
        ("sidebar", None, "sidebar"),
        ("sidebar-auto-hide", Some("autoHideTabs"), "sidebar"),
        ("minimalism", Some("minimalismMode"), "toolbar"),
    ];
    for (layout, flag, address_bar) in layouts {
        for look in ["light", "dark"] {
            shoot_the_copy_url_hint_in(layout, flag, address_bar, look);
        }
    }
}

fn shoot_the_copy_url_hint_in(layout: &str, flag: Option<&str>, address_bar: &str, look: &str) {
    let mut shot = Shot::open(|host, _| {
        let mut patch = SettingsPatch::new()
            .set("appearance", look)
            .set("addressBar", address_bar);
        if let Some(setting) = flag {
            patch = patch.set(setting, true);
        }
        host.dispatch(Action::UpdateSettings {
            patch,
            from_sync: false,
        });
    });
    key(&mut shot, "cmd-l");
    key(&mut shot, "cmd-c");
    key(&mut shot, "escape");
    for _ in 0..10 {
        shot.cx.advance_clock(std::time::Duration::from_millis(100));
        shot.settle();
    }
    assert!(
        shot.cx
            .update_window(shot.handle, |_, window, _| window
                .debug_bounds("toast-keys")
                .is_some())
            .expect("the window is open"),
        "the hint's keycap is drawn in the {layout} layout"
    );
    shot.save(&format!("copy-url-hint-{layout}-{look}"), 0, 2000);
}

pub(super) fn film_the_copy_url_hint_arriving() {
    for look in ["light", "dark"] {
        let mut shot = Shot::open(|host, _| {
            host.dispatch(Action::UpdateSettings {
                patch: SettingsPatch::new().set("appearance", look),
                from_sync: false,
            });
        });
        key(&mut shot, "cmd-l");
        key(&mut shot, "cmd-c");
        press_key(&mut shot, "escape");
        for n in 0..48 {
            save_toast_frame(&mut shot, &format!("copy-url-hint-film-{look}"), n);
            ui::sidebar::motion_clock::advance(FRAME);
        }
    }
}

fn save_toast_frame(shot: &mut Shot, name: &str, n: usize) {
    shot.cx
        .update_window(shot.handle, |_, window, _| window.refresh())
        .expect("the window is open");
    shot.cx.run_until_parked();
    let image = shot
        .cx
        .capture_screenshot(shot.handle)
        .expect("an offscreen render");
    let (viewport, toasts) = shot
        .cx
        .update_window(shot.handle, |_, window, _| {
            (
                f32::from(window.viewport_size().width),
                window.debug_bounds("toasts"),
            )
        })
        .expect("the window is open");
    let toasts = toasts.expect("the hint's layer is drawn");
    let scale = image.width() as f32 / viewport;
    let centre = f32::from(toasts.center().x);
    let (width, height) = (520.0, 90.0);
    let left = ((centre - width / 2.0).max(0.0) * scale) as u32;
    let top = ((f32::from(toasts.origin.y) - 20.0).max(0.0) * scale) as u32;
    let w = ((width * scale) as u32).min(image.width() - left);
    let h = ((height * scale) as u32).min(image.height() - top);
    let crop = image::imageops::crop_imm(&image, left, top, w, h).to_image();
    let dir = shots_dir();
    let label = shot_label();
    crop.save(dir.join(format!("{name}-{label}-{n:02}.png")))
        .expect("the png is written");
}
