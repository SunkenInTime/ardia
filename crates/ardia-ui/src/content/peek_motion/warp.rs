use super::{
    Affine, CLOSE_RESPONSE, FADE_SECONDS, PeekEntrance, PeekFrame, PeekMotion, PeekOutcome,
    PeekPhase, SCRIM_RESPONSE, StageGeometry, unit,
};
use crate::content::peek_genie::{self, GENIE_COLUMNS, GENIE_POINTS};

#[derive(Clone, Copy, Debug, Default)]
pub struct Warp {
    pub can: bool,
    pub(super) start: f64,
    pub(super) close: Option<CloseWarp>,
    pub(super) chrome_in: Option<f64>,
    pub(super) chrome_gone: bool,
}

impl Warp {
    pub fn able(can: bool) -> Self {
        Warp {
            can,
            ..Warp::default()
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct CloseWarp {
    start: f64,
    card: Affine,
    offsets: [[f32; 2]; GENIE_POINTS],
    alpha: f64,
    scrim: f64,
}

impl PeekMotion {
    pub fn warping(&self) -> bool {
        (self.phase == PeekPhase::Entering && self.entrance == PeekEntrance::Genie)
            || (self.phase == PeekPhase::Closing && self.warp.close.is_some())
    }

    pub(super) fn chrome_fading(&self) -> bool {
        self.warp
            .chrome_in
            .is_some_and(|start| self.clock - start < FADE_SECONDS)
    }

    pub(super) fn chrome_in_value(&self, now: f64) -> f64 {
        self.warp
            .chrome_in
            .map_or(1.0, |start| unit((now - start) / FADE_SECONDS))
            * if self.warp.chrome_gone { 0.0 } else { 1.0 }
    }

    fn fall_back(&mut self, now: f64) {
        ardia_telemetry::counts::count("peek_mesh_fallbacks");
        self.entrance = PeekEntrance::Affine;
        self.presence.jump(0.0);
        self.presence.aim(1.0, Some(SCRIM_RESPONSE));
        self.warp.start = now;
    }

    pub(super) fn end_warp(&mut self, now: f64) {
        if self.phase == PeekPhase::Entering && self.entrance == PeekEntrance::Genie {
            ardia_telemetry::counts::count("peek_entrance_interrupts");
            self.snap_open(now);
            self.warp.chrome_in = Some(now);
        }
    }

    pub(super) fn start_genie_close(&mut self, shown: &PeekFrame, now: f64) {
        let Some(g) = self.geometry else {
            return;
        };
        let rest = peek_genie::rest_grid(g.card);
        let mut offsets = [[0.0f32; 2]; GENIE_POINTS];
        if let Some(mesh) = shown.mesh {
            for (i, offset) in offsets.iter_mut().enumerate() {
                let from = shown.card.apply_point(rest.points[i]);
                *offset = [mesh.points[i][0] - from[0], mesh.points[i][1] - from[1]];
            }
        }
        self.warp.close = Some(CloseWarp {
            start: now,
            card: shown.card,
            offsets,
            alpha: f64::from(shown.card_alpha),
            scrim: f64::from(shown.scrim_alpha),
        });
        self.warp.chrome_in = None;
    }

    fn close_warp_frame(
        &self,
        g: &StageGeometry,
        w: &CloseWarp,
        now: f64,
        mut f: PeekFrame,
    ) -> PeekFrame {
        let t = now - w.start;
        let shrink = w.card.apply(g.card);
        let rows = peek_genie::row_aways(shrink, g.source, t, false);
        let mut mesh = peek_genie::genie_grid(shrink, g.source, &rows);
        for (i, p) in mesh.points.iter_mut().enumerate() {
            let keep = 1.0 - rows[i / (GENIE_COLUMNS + 1)] as f32;
            p[0] += w.offsets[i][0] * keep;
            p[1] += w.offsets[i][1] * keep;
        }
        peek_genie::hold_rows_in_order(&mut mesh);
        mesh.card = g.card;
        let nearest = rows.iter().copied().fold(1.0, f64::min);
        f.card = w.card;
        f.page = Affine::mapping(g.page, g.rest);
        f.shown_page = g.rest;
        f.mesh = Some(mesh);
        f.card_alpha =
            unit(w.alpha * peek_genie::smooth((1.0 - nearest) / peek_genie::CLOSE_FADE_SPAN))
                as f32;
        f.chrome_alpha = 0.0;
        f.scrim_alpha = unit(w.scrim * peek_genie::remaining(t, SCRIM_RESPONSE)) as f32;
        f
    }

    pub(super) fn advance_genie_entrance(&mut self, now: f64) {
        if !self.warp.can {
            self.fall_back(now);
        } else if self.geometry.is_some_and(|g| {
            peek_genie::genie_settled(g.card, g.source, now - self.warp.start, true)
        }) {
            self.snap_open(now);
            self.warp.chrome_in = Some(now);
        }
    }

    pub(super) fn advance_genie_close(&mut self, now: f64) {
        if !self.warp.can {
            self.warp.close = None;
            self.warp.chrome_gone = true;
            self.presence.jump(1.0);
            self.presence.aim(0.0, Some(CLOSE_RESPONSE));
            self.m.aim(self.m.value.min(0.0), Some(CLOSE_RESPONSE));
        } else if let (Some(g), Some(w)) = (self.geometry, self.warp.close)
            && peek_genie::genie_settled(g.card, g.source, now - w.start, false)
        {
            self.finish(PeekOutcome::Closed);
        }
    }

    pub(super) fn warp_frame(
        &self,
        g: &StageGeometry,
        base: Affine,
        now: f64,
        mut f: PeekFrame,
    ) -> Option<PeekFrame> {
        if let Some(w) = self.warp.close.filter(|_| self.phase == PeekPhase::Closing) {
            return Some(self.close_warp_frame(g, &w, now, f));
        }
        if self.phase != PeekPhase::Entering || self.entrance != PeekEntrance::Genie {
            return None;
        }
        let t = now - self.warp.start;
        let aways = peek_genie::row_aways(g.card, g.source, t, true);
        f.page = base;
        f.shown_page = g.rest;
        f.mesh = Some(peek_genie::genie_grid(g.card, g.source, &aways));
        f.card_alpha = 1.0;
        f.chrome_alpha = 0.0;
        f.scrim_alpha = (1.0 - peek_genie::remaining(t, SCRIM_RESPONSE)) as f32;
        Some(f)
    }
}
