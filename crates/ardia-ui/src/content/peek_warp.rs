use crate::content::peek_motion::{PeekFrame, StageGeometry};
use crate::content::peek_overlay::{SCRIM_DARK, SCRIM_LIGHT};
use crate::primitives::theme_bridge::hsla;
use crate::scale::px;
use crate::window::layout::Rect;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PageSurface {
    pub native: bool,
    pub internal: bool,
    pub retiring: bool,
}

impl PageSurface {
    pub fn warps(self, platform_warps: bool) -> bool {
        platform_warps && self.native && !self.internal && !self.retiring
    }
}

pub fn gpui_scrim_height(frame: &PeekFrame, g: &StageGeometry, area_height: f32) -> f32 {
    if frame.mesh.is_some() {
        g.tab.y.clamp(0.0, area_height)
    } else {
        area_height
    }
}

pub fn scrim_band(
    scrim: gpui::Stateful<gpui::Div>,
    frame: &PeekFrame,
    g: &StageGeometry,
    area_height: f32,
    radius: f32,
) -> gpui::Stateful<gpui::Div> {
    use gpui::Styled;
    let scrim = scrim
        .h(px(gpui_scrim_height(frame, g, area_height)))
        .rounded_t(px(radius));
    if frame.mesh.is_some() {
        scrim
    } else {
        scrim.rounded_b(px(radius))
    }
}

pub fn side_controls_alpha(frame: &PeekFrame) -> f32 {
    frame.scrim_alpha.min(frame.chrome_alpha).clamp(0.0, 1.0)
}

pub fn page_opacity(frame: &PeekFrame) -> f32 {
    if frame.mesh.is_some() {
        1.0
    } else {
        frame.card_alpha.clamp(0.0, 1.0)
    }
}

pub fn input_shield(
    frame: &PeekFrame,
    on_pinch: Option<&crate::content::peek_overlay::PeekPinch>,
) -> Option<gpui::Stateful<gpui::Div>> {
    use gpui::{InteractiveElement, Styled};
    frame.mesh.map(|_| {
        let shield = gpui::div()
            .id("peek-warp-shield")
            .absolute()
            .inset_0()
            .occlude();
        match on_pinch.cloned() {
            Some(listener) => shield.on_pinch(move |event, window, cx| listener(event, window, cx)),
            None => shield,
        }
    })
}

pub fn warp_stage(area: Rect, page_top: f32) -> Rect {
    let top = page_top.clamp(0.0, area.h);
    Rect::new(area.x, area.y + top, area.w, area.h - top)
}

pub fn peek_warp(
    frame: &PeekFrame,
    area: Rect,
    page_top: f32,
    dark: bool,
) -> Option<gpui::NativeViewWarp> {
    let mesh = frame.mesh?;
    let stage = warp_stage(area, page_top);
    let scrim = if dark { SCRIM_DARK } else { SCRIM_LIGHT };
    let to = mesh
        .page_mesh(frame.shown_page)
        .into_iter()
        .map(|[x, y]| gpui::point(px(area.x + x), px(area.y + y)))
        .collect();
    Some(gpui::NativeViewWarp {
        stage: gpui::Bounds::new(
            gpui::point(px(stage.x), px(stage.y)),
            gpui::size(px(stage.w), px(stage.h)),
        ),
        backdrop: hsla(ardia_theme::tokens::SHADE)
            .opacity(scrim * frame.scrim_alpha.clamp(0.0, 1.0)),
        opacity: frame.card_alpha.clamp(0.0, 1.0),
        rows: crate::content::peek_genie::PAGE_MESH_ROWS,
        columns: crate::content::peek_genie::PAGE_MESH_COLUMNS,
        to,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::peek_motion::{stage_geometry, stage_input};
    use ardia_state::settings::PeekButtons;

    #[test]
    fn a_warping_frame_hands_the_page_its_mesh_in_window_points() {
        use crate::content::peek_genie::{PAGE_MESH_COLUMNS, PAGE_MESH_ROWS, rest_grid};
        let area = Rect::new(240.0, 52.0, 1200.0, 800.0);
        let card = Rect::new(66.0, 44.0, 1068.0, 712.0);
        let page = Rect::new(72.0, 82.0, 1056.0, 668.0);
        let frame = PeekFrame {
            mesh: Some(rest_grid(card)),
            shown_page: page,
            scrim_alpha: 0.5,
            card_alpha: 0.75,
            ..PeekFrame::default()
        };
        let warp = peek_warp(&frame, area, 40.0, true).expect("a mesh frame warps");
        assert!(warp.is_valid());
        assert_eq!(
            (warp.rows, warp.columns),
            (PAGE_MESH_ROWS, PAGE_MESH_COLUMNS)
        );
        let at = |v: f32| v * crate::scale::current();
        assert!((f32::from(warp.to[0].x) - at(area.x + page.x)).abs() < 1e-2);
        assert!((f32::from(warp.to[0].y) - at(area.y + page.y)).abs() < 1e-2);
        assert!((f32::from(warp.stage.origin.y) - at(area.y + 40.0)).abs() < 1e-2);
        assert!((f32::from(warp.stage.size.height) - at(area.h - 40.0)).abs() < 1e-2);
        assert!((warp.backdrop.a - SCRIM_DARK * 0.5).abs() < 1e-4);
        assert_eq!(warp.opacity, 0.75);
        assert!(peek_warp(&PeekFrame::default(), area, 40.0, true).is_none());
        let g = stage_geometry(stage_input(
            area,
            Rect::new(area.x, area.y + 40.0, area.w, area.h - 40.0),
            9.0,
            10.0,
            PeekButtons::Top,
            None,
        ));
        assert_eq!(gpui_scrim_height(&frame, &g, area.h), 40.0);
        assert_eq!(gpui_scrim_height(&PeekFrame::default(), &g, area.h), area.h);
        assert_eq!(page_opacity(&frame), 1.0);
        assert!(input_shield(&frame, None).is_some());
        assert!(input_shield(&PeekFrame::default(), None).is_none());
    }

    #[test]
    fn the_page_takes_no_input_on_any_frame_of_a_warp_open_or_close() {
        use crate::content::peek_motion::{PeekMotion, PeekPhase, StageInput, Warp};
        let mut m = PeekMotion::default();
        m.warp = Warp::able(true);
        m.begin(0.0, true);
        m.set_geometry(
            stage_geometry(StageInput {
                width: 1200.0,
                height: 800.0,
                page_top: 40.0,
                inset: 9.0,
                radius: 10.0,
                buttons: PeekButtons::Top,
                from: Some([150.0, 120.0]),
                at_tab_size: false,
            }),
            0.0,
        );
        m.mark_ready(0.0);
        let (mut warped, mut rested, mut closed) = (0, 0, false);
        for step in 1..=240 {
            let t = f64::from(step) / 120.0;
            if step == 120 {
                assert!(m.close(t));
            }
            m.advance(t);
            let frame = m.frame(t);
            if m.warping() {
                warped += 1;
                assert!(
                    input_shield(&frame, None).is_some(),
                    "unshielded warp frame at {t}"
                );
            } else if m.phase() == PeekPhase::Open {
                rested += 1;
                assert!(
                    input_shield(&frame, None).is_none(),
                    "shielded resting frame at {t}"
                );
            }
            closed |= m.phase() == PeekPhase::Finished;
        }
        assert!(warped > 40 && rested > 20 && closed);
    }

    #[test]
    fn only_a_native_page_with_no_retiring_swap_warps() {
        for bits in 0..16u8 {
            let surface = PageSurface {
                native: bits & 1 != 0,
                internal: bits & 2 != 0,
                retiring: bits & 4 != 0,
            };
            let platform = bits & 8 != 0;
            let expected = bits == 1 | 8;
            assert_eq!(
                surface.warps(platform),
                expected,
                "{surface:?} platform {platform}"
            );
        }
    }

    #[test]
    fn a_peek_whose_page_is_mid_engine_switch_keeps_the_zoom() {
        use crate::content::peek_motion::{PeekEntrance, PeekMotion, Warp};
        let retiring = PageSurface {
            native: true,
            internal: false,
            retiring: true,
        };
        let mut m = PeekMotion::default();
        m.warp = Warp::able(retiring.warps(true));
        m.begin(0.0, true);
        m.set_geometry(
            stage_geometry(stage_input(
                Rect::new(0.0, 0.0, 1200.0, 800.0),
                Rect::new(0.0, 40.0, 1200.0, 760.0),
                9.0,
                10.0,
                PeekButtons::Top,
                Some([150.0, 120.0]),
            )),
            0.0,
        );
        m.mark_ready(0.0);
        assert_eq!(m.entrance(), PeekEntrance::Affine);
        assert!(m.frame(0.05).mesh.is_none());
        assert!(m.close(1.0));
        assert!(!m.warping());
        assert!(m.frame(1.05).mesh.is_none());
    }

    #[test]
    fn side_buttons_stay_hidden_and_unpressable_while_the_page_warps() {
        use crate::content::peek_motion::{PeekMotion, PeekPhase, StageInput, Warp};
        use crate::content::peek_overlay::LEAST_SHOWN_OPACITY;
        for buttons in [PeekButtons::Left, PeekButtons::Right] {
            let mut m = PeekMotion::default();
            m.warp = Warp::able(true);
            m.begin(0.0, true);
            m.set_geometry(
                stage_geometry(StageInput {
                    width: 1200.0,
                    height: 800.0,
                    page_top: 40.0,
                    inset: 9.0,
                    radius: 10.0,
                    buttons,
                    from: Some([150.0, 120.0]),
                    at_tab_size: false,
                }),
                0.0,
            );
            m.mark_ready(0.0);
            let (mut warped, mut shown) = (0, 0);
            for step in 1..=240 {
                let t = f64::from(step) / 120.0;
                if step == 120 {
                    assert!(m.close(t));
                }
                m.advance(t);
                let alpha = side_controls_alpha(&m.frame(t));
                if m.warping() {
                    warped += 1;
                    assert!(
                        alpha < LEAST_SHOWN_OPACITY,
                        "{buttons:?} side buttons shown at {t}"
                    );
                } else if m.phase() == PeekPhase::Open && alpha >= 1.0 {
                    shown += 1;
                }
            }
            assert!(warped > 40 && shown > 20, "{buttons:?} {warped} {shown}");
        }
    }
}
