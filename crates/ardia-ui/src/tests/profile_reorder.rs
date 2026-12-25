use ardia_state::settings::SettingsPatch;
use ardia_state::{Action, ProfileId};
use gpui::{Modifiers, MouseButton, TestAppContext, point};

use super::support::{Browser, dot_selector};
use crate::scale::px;
use crate::sidebar::footer::switcher_cell;

const DRAG_STEPS: u8 = 16;

fn open_with_icon_at(cx: &mut TestAppContext, icon_at: usize) -> Browser {
    let browser = Browser::open(cx);
    let first = browser.state().profile_order[0].clone();
    browser.act(
        cx,
        Action::UpdateProfile {
            profile: first,
            patch: ardia_state::actions::ProfilePatch {
                icon: Some((icon_at == 0).then(|| "🏠".into())),
                ..Default::default()
            },
        },
    );
    for (index, name) in ["Work", "Side"].into_iter().enumerate() {
        browser.act(
            cx,
            Action::CreateProfile {
                name: name.into(),
                color: None,
                icon: (icon_at == index + 1).then(|| "🏠".into()),
            },
        );
    }
    browser.redraw(cx);
    browser
}

fn drag_onto(browser: &Browser, cx: &mut TestAppContext, from: &ProfileId, onto: &ProfileId) {
    let start = browser.drawn(cx, dot_selector(from)).center();
    let target = browser.drawn(cx, dot_selector(onto));
    let end = if target.center().x > start.x {
        target.right() + px(6.)
    } else {
        target.left() - px(6.)
    };
    let mut visual = browser.visual(cx);
    visual.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    visual.run_until_parked();
    let mut at = start;
    for step in 1..=DRAG_STEPS {
        at = point(
            start.x + (end - start.x) * (f32::from(step) / f32::from(DRAG_STEPS)),
            start.y,
        );
        visual.simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
        visual.run_until_parked();
    }
    visual.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    visual.run_until_parked();
}

#[gpui::test]
fn a_profile_dragged_past_the_others_lands_at_either_end(cx: &mut TestAppContext) {
    for address_bar in ["toolbar", "sidebar"] {
        for icon_at in 0..3 {
            for from in 0..3 {
                for onto in [0, 2] {
                    if from == onto {
                        continue;
                    }
                    let browser = open_with_icon_at(cx, icon_at);
                    browser.patch(cx, SettingsPatch::new().set("addressBar", address_bar));
                    browser.redraw(cx);
                    let order = browser.state().profile_order.to_vec();
                    for (index, id) in order.iter().enumerate() {
                        assert_eq!(
                            f32::from(browser.drawn(cx, dot_selector(id)).size.width),
                            switcher_cell(index == icon_at),
                            "{address_bar}: cell {index} with the icon at {icon_at}"
                        );
                    }
                    let mut expected = order.clone();
                    let moved = expected.remove(from);
                    expected.insert(onto, moved);
                    drag_onto(&browser, cx, &order[from], &order[onto]);
                    assert_eq!(
                        browser.state().profile_order.to_vec(),
                        expected,
                        "{address_bar}: icon at {icon_at}, {from} dragged past {onto}"
                    );
                }
            }
        }
    }
}

#[gpui::test]
fn tabs_across_the_top_draw_no_profile_dots(cx: &mut TestAppContext) {
    let browser = open_with_icon_at(cx, 1);
    let order = browser.state().profile_order.to_vec();
    assert!(browser.bounds(cx, dot_selector(&order[1])).is_some());
    browser.patch(cx, SettingsPatch::new().set("tabLayout", "top"));
    browser.redraw(cx);
    for id in &order {
        assert!(browser.bounds(cx, dot_selector(id)).is_none(), "{id}");
    }
}
