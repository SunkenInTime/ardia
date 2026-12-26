#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HoleRect {
    pub bounds: [f32; 4],
    pub clip: [f32; 4],
    pub radii: [f32; 4],
}

pub fn clip_hole(bounds: [f32; 4], mask: [f32; 4], radii: [f32; 4]) -> Option<HoleRect> {
    if !bounds.iter().all(|v| v.is_finite()) || !mask.iter().all(|v| v.is_finite()) {
        return None;
    }
    if !(bounds[2] > bounds[0] && bounds[3] > bounds[1]) {
        return None;
    }
    let bw = bounds[2] - bounds[0];
    let bh = bounds[3] - bounds[1];
    if !bw.is_finite() || !bh.is_finite() || bw <= 0.0 || bh <= 0.0 {
        return None;
    }
    let left = bounds[0].max(mask[0]);
    let top = bounds[1].max(mask[1]);
    let right = bounds[2].min(mask[2]);
    let bottom = bounds[3].min(mask[3]);
    if !(right > left && bottom > top) {
        return None;
    }
    let cw = right - left;
    let ch = bottom - top;
    if !cw.is_finite() || !ch.is_finite() || cw <= 0.0 || ch <= 0.0 {
        return None;
    }
    let max_r = (bw.min(bh) * 0.5).max(0.0);
    let clamp = |r: f32| {
        if !r.is_finite() || r <= 0.0 {
            0.0
        } else {
            r.min(max_r)
        }
    };
    Some(HoleRect {
        bounds,
        clip: [left, top, right, bottom],
        radii: [
            clamp(radii[0]),
            clamp(radii[1]),
            clamp(radii[2]),
            clamp(radii[3]),
        ],
    })
}

pub fn point_in_rounded_rect(x: f32, y: f32, hole: HoleRect) -> bool {
    if !x.is_finite() || !y.is_finite() {
        return false;
    }
    if !(x >= hole.clip[0] && x <= hole.clip[2] && y >= hole.clip[1] && y <= hole.clip[3]) {
        return false;
    }
    if !(x >= hole.bounds[0] && x <= hole.bounds[2] && y >= hole.bounds[1] && y <= hole.bounds[3]) {
        return false;
    }
    let in_corner = |dx: f32, dy: f32, r: f32| {
        if dx > r || dy > r {
            return false;
        }
        let scale = if r > 1e15 {
            f32::from_bits(0x1f80_0000)
        } else {
            1.0
        };
        let sx = dx * scale;
        let sy = dy * scale;
        let sr = r * scale;
        sx * sx + sy * sy <= sr * sr
    };
    let [left, top, right, bottom] = hole.bounds;
    let tl = hole.radii[0];
    if tl > 0.0 && x < left + tl && y < top + tl && !in_corner(left + tl - x, top + tl - y, tl) {
        return false;
    }
    let tr = hole.radii[1];
    if tr > 0.0 && x > right - tr && y < top + tr && !in_corner(x - (right - tr), top + tr - y, tr)
    {
        return false;
    }
    let br = hole.radii[2];
    if br > 0.0
        && x > right - br
        && y > bottom - br
        && !in_corner(x - (right - br), y - (bottom - br), br)
    {
        return false;
    }
    let bl = hole.radii[3];
    if bl > 0.0
        && x < left + bl
        && y > bottom - bl
        && !in_corner(left + bl - x, y - (bottom - bl), bl)
    {
        return false;
    }
    true
}

pub fn point_in_triangle(x: f32, y: f32, tri: [[f32; 2]; 3]) -> bool {
    if !x.is_finite() || !y.is_finite() || !tri.iter().flatten().all(|v| v.is_finite()) {
        return false;
    }
    let [ax, ay] = [f64::from(tri[0][0]), f64::from(tri[0][1])];
    let [bx, by] = [f64::from(tri[1][0]), f64::from(tri[1][1])];
    let [cx, cy] = [f64::from(tri[2][0]), f64::from(tri[2][1])];
    let area = (bx - ax) * (cy - ay) - (by - ay) * (cx - ax);
    if area == 0.0 {
        return false;
    }
    let px = f64::from(x);
    let py = f64::from(y);
    let d0 = (px - bx) * (ay - by) - (ax - bx) * (py - by);
    let d1 = (px - cx) * (by - cy) - (bx - cx) * (py - cy);
    let d2 = (px - ax) * (cy - ay) - (cx - ax) * (py - ay);
    let has_neg = d0 < 0.0 || d1 < 0.0 || d2 < 0.0;
    let has_pos = d0 > 0.0 || d1 > 0.0 || d2 > 0.0;
    !(has_neg && has_pos)
}

pub fn rect_covered_by_clipped_triangle(
    surface: [f32; 4],
    clip: [f32; 4],
    tri: [[f32; 2]; 3],
) -> bool {
    if !surface.iter().all(|v| v.is_finite()) || !clip.iter().all(|v| v.is_finite()) {
        return false;
    }
    if !(surface[0] >= clip[0]
        && surface[2] <= clip[2]
        && surface[1] >= clip[1]
        && surface[3] <= clip[3])
    {
        return false;
    }
    point_in_triangle(surface[0], surface[1], tri)
        && point_in_triangle(surface[2], surface[1], tri)
        && point_in_triangle(surface[2], surface[3], tri)
        && point_in_triangle(surface[0], surface[3], tri)
}

pub fn inscribed_bands(hole: HoleRect) -> [[f32; 4]; 2] {
    let [left, top, right, bottom] = hole.bounds;
    let [cl, ct, cr, cb] = hole.clip;
    let [tl, tr, br, bl] = hole.radii;
    [
        [
            left.max(cl),
            (top + tl.max(tr)).max(ct),
            right.min(cr),
            (bottom - bl.max(br)).min(cb),
        ],
        [
            (left + tl.max(bl)).max(cl),
            top.max(ct),
            (right - tr.max(br)).min(cr),
            bottom.min(cb),
        ],
    ]
}

pub fn subtract_band(piece: [f32; 4], band: [f32; 4]) -> ([[f32; 4]; 4], usize) {
    let [x0, y0, x1, y1] = piece;
    let [hx0, hy0, hx1, hy1] = band;
    let mut out = [[0.0f32; 4]; 4];
    if hx1 <= x0 || x1 <= hx0 || hy1 <= y0 || y1 <= hy0 {
        out[0] = piece;
        return (out, 1);
    }
    let mid0 = y0.max(hy0);
    let mid1 = y1.min(hy1);
    let mut count = 0usize;
    let top_cut = [x0, y0, x1, hy0];
    if top_cut[2] > top_cut[0] && top_cut[3] > top_cut[1] {
        out[count] = top_cut;
        count += 1;
    }
    let bottom_cut = [x0, hy1, x1, y1];
    if bottom_cut[2] > bottom_cut[0] && bottom_cut[3] > bottom_cut[1] {
        out[count] = bottom_cut;
        count += 1;
    }
    let left_cut = [x0, mid0, hx0, mid1];
    if left_cut[2] > left_cut[0] && left_cut[3] > left_cut[1] {
        out[count] = left_cut;
        count += 1;
    }
    let right_cut = [hx1, mid0, x1, mid1];
    if right_cut[2] > right_cut[0] && right_cut[3] > right_cut[1] {
        out[count] = right_cut;
        count += 1;
    }
    (out, count)
}

const MAX_PIECES: usize = 64;

pub fn rect_fully_covered(surface: [f32; 4], holes: &[HoleRect]) -> bool {
    if !surface.iter().all(|v| v.is_finite())
        || !(surface[2] > surface[0] && surface[3] > surface[1])
    {
        return true;
    }
    if holes.is_empty() {
        return false;
    }
    for &hole in holes {
        if point_in_rounded_rect(surface[0], surface[1], hole)
            && point_in_rounded_rect(surface[2], surface[1], hole)
            && point_in_rounded_rect(surface[2], surface[3], hole)
            && point_in_rounded_rect(surface[0], surface[3], hole)
        {
            return true;
        }
    }
    let mut pieces = [[0.0f32; 4]; MAX_PIECES];
    pieces[0] = surface;
    let mut count = 1usize;
    let mut next = [[0.0f32; 4]; MAX_PIECES];
    for &hole in holes {
        for band in inscribed_bands(hole) {
            if !(band[2] > band[0] && band[3] > band[1]) {
                continue;
            }
            let mut next_count = 0usize;
            for piece in &pieces[..count] {
                let (split, split_count) = subtract_band(*piece, band);
                for item in &split[..split_count] {
                    if next_count >= MAX_PIECES {
                        return false;
                    }
                    next[next_count] = *item;
                    next_count += 1;
                }
            }
            if next_count == 0 {
                return true;
            }
            pieces[..next_count].copy_from_slice(&next[..next_count]);
            count = next_count;
        }
    }
    count == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipped_rounded_hole_preserves_corner_cutout() {
        let hole = clip_hole(
            [0.0, 0.0, 100.0, 100.0],
            [1.0, 0.0, 100.0, 100.0],
            [40.0; 4],
        )
        .expect("clipped hole");
        assert_eq!(hole.bounds, [0.0, 0.0, 100.0, 100.0]);
        assert_eq!(hole.clip, [1.0, 0.0, 100.0, 100.0]);
        assert_eq!(hole.radii, [40.0; 4]);
        assert!(!point_in_rounded_rect(2.0, 2.0, hole));
        assert!(!rect_fully_covered([1.0, 1.0, 10.0, 10.0], &[hole]));
        assert!(rect_fully_covered([40.0, 40.0, 60.0, 60.0], &[hole]));
    }

    #[test]
    fn multi_hole_full_cover_handles_adjacent_and_partial_overlaps() {
        let left = clip_hole([0.0, 0.0, 60.0, 100.0], [0.0, 0.0, 60.0, 100.0], [0.0; 4]).unwrap();
        let right = clip_hole(
            [50.0, 0.0, 100.0, 100.0],
            [50.0, 0.0, 100.0, 100.0],
            [0.0; 4],
        )
        .unwrap();
        assert!(rect_fully_covered([10.0, 10.0, 90.0, 90.0], &[left, right]));
        assert!(!rect_fully_covered(
            [10.0, 10.0, 105.0, 90.0],
            &[left, right]
        ));
    }

    #[test]
    fn clipped_triangle_only_covers_interior_rectangles() {
        let tri = [[0.0, 0.0], [100.0, 0.0], [50.0, 100.0]];
        let clip = [0.0, 0.0, 100.0, 100.0];
        assert!(rect_covered_by_clipped_triangle(
            [40.0, 5.0, 60.0, 20.0],
            clip,
            tri
        ));
        assert!(!rect_covered_by_clipped_triangle(
            [0.0, 80.0, 10.0, 90.0],
            clip,
            tri
        ));
    }
}
