const REACH_SLACK: f32 = 0.05;

pub fn trade_index(cells: &[(f32, f32)], from: usize, shift: f32) -> usize {
    let Some((start, width)) = cells.get(from).copied() else {
        return 0;
    };
    let left = start + shift;
    let right = left + width;
    let center = left + width / 2.0;
    cells
        .iter()
        .enumerate()
        .filter(|(index, (cell_left, cell_width))| {
            let cell_center = cell_left + cell_width / 2.0;
            if *index < from {
                cell_center < center && cell_left + REACH_SLACK < left
            } else {
                *index > from
                    && (cell_center <= center || cell_left + cell_width <= right + REACH_SLACK)
            }
        })
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cells(widths: &[f32], gap: f32) -> Vec<(f32, f32)> {
        widths
            .iter()
            .scan(0.0, |left, width| {
                let cell = (*left, *width);
                *left += width + gap;
                Some(cell)
            })
            .collect()
    }

    fn reach(cells: &[(f32, f32)], from: usize) -> (f32, f32) {
        let (start, width) = cells[from];
        let (last_left, last_width) = cells[cells.len() - 1];
        (-start, last_left + last_width - start - width)
    }

    #[test]
    fn every_cell_reaches_every_place_in_order_whatever_the_widths() {
        let choices = [4.0, 7.3, 12.0, 22.0, 26.0, 140.7];
        for count in 2..=5u32 {
            for pick in 0..choices.len().pow(count) {
                let widths: Vec<f32> = (0..count)
                    .map(|at| choices[pick / choices.len().pow(at) % choices.len()])
                    .collect();
                for gap in [0.0, 2.0] {
                    let cells = cells(&widths, gap);
                    for from in 0..cells.len() {
                        let (low, high) = reach(&cells, from);
                        assert_eq!(trade_index(&cells, from, 0.0), from, "{widths:?} {from}");
                        assert_eq!(trade_index(&cells, from, low), 0, "{widths:?} {from}");
                        assert_eq!(
                            trade_index(&cells, from, high),
                            cells.len() - 1,
                            "{widths:?} {from}"
                        );
                        let steps = 64;
                        let mut last = 0;
                        for step in 0..=steps {
                            let shift = low + (high - low) * step as f32 / steps as f32;
                            let to = trade_index(&cells, from, shift);
                            assert!(to >= last, "{widths:?} {from} went back at {shift}");
                            last = to;
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn equal_cells_still_trade_when_their_centres_meet() {
        let cells = cells(&[12.0, 12.0, 12.0], 0.0);
        assert_eq!(trade_index(&cells, 0, 11.9), 0);
        assert_eq!(trade_index(&cells, 0, 12.0), 1);
        assert_eq!(trade_index(&cells, 2, -11.9), 2);
        assert_eq!(trade_index(&cells, 2, -12.0), 1);
    }

    #[test]
    fn a_narrow_cell_still_trades_with_a_wide_one_when_their_centres_meet() {
        let cells = cells(&[12.0, 26.0, 12.0], 0.0);
        assert_eq!(trade_index(&cells, 0, 18.9), 0);
        assert_eq!(trade_index(&cells, 0, 19.0), 1);
        assert_eq!(trade_index(&cells, 2, -18.9), 2);
        assert_eq!(trade_index(&cells, 2, -19.0), 1);
    }

    #[test]
    fn a_missing_cell_trades_nothing() {
        assert_eq!(trade_index(&[], 0, 5.0), 0);
    }
}
