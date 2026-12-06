//! Squarified treemap layout (Bruls, Huizing, van Wijk, 2000). Pure geometry:
//! the UI draws the rectangles with egui's painter (ARCHITECTURE §10).

/// Axis-aligned rectangle in UI points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// Lays out `sizes` (must be sorted largest first) inside `area`. Returns one
/// rectangle per size, in the same order. Zero sizes get empty rectangles.
pub fn squarify(sizes: &[u64], area: Rect) -> Vec<Rect> {
    let mut out = vec![Rect { x: area.x, y: area.y, w: 0.0, h: 0.0 }; sizes.len()];
    let total: f64 = sizes.iter().map(|&s| s as f64).sum();
    if total <= 0.0 || area.w <= 0.0 || area.h <= 0.0 {
        return out;
    }
    let scale = f64::from(area.w) * f64::from(area.h) / total;
    let areas: Vec<f64> = sizes.iter().map(|&s| s as f64 * scale).collect();

    let mut free = area;
    let mut start = 0;
    while start < areas.len() && areas[start] > 0.0 {
        let side = f64::from(free.w.min(free.h));
        // Grow the row while the worst aspect ratio improves.
        let mut end = start + 1;
        let mut row_sum = areas[start];
        while end < areas.len() && areas[end] > 0.0 {
            let next = row_sum + areas[end];
            if worst(&areas[start..=end], next, side) > worst(&areas[start..end], row_sum, side) {
                break;
            }
            row_sum = next;
            end += 1;
        }
        // Place the row along the shorter side of the free rectangle.
        let thickness = (row_sum / side) as f32;
        let mut offset = 0.0f32;
        for i in start..end {
            let len = (areas[i] / f64::from(thickness.max(f32::MIN_POSITIVE))) as f32;
            out[i] = if free.w >= free.h {
                Rect { x: free.x, y: free.y + offset, w: thickness, h: len }
            } else {
                Rect { x: free.x + offset, y: free.y, w: len, h: thickness }
            };
            offset += len;
        }
        if free.w >= free.h {
            free.x += thickness;
            free.w = (free.w - thickness).max(0.0);
        } else {
            free.y += thickness;
            free.h = (free.h - thickness).max(0.0);
        }
        start = end;
    }
    out
}

/// Worst aspect ratio of a row with total `sum` laid along `side`.
fn worst(row: &[f64], sum: f64, side: f64) -> f64 {
    let (min, max) = row.iter().fold((f64::MAX, 0.0f64), |(lo, hi), &a| (lo.min(a), hi.max(a)));
    let s2 = side * side;
    let sum2 = sum * sum;
    (s2 * max / sum2).max(sum2 / (s2 * min))
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect { x: 0.0, y: 0.0, w: 600.0, h: 400.0 };

    #[test]
    fn areas_are_proportional_and_inside() {
        let sizes = [6u64, 6, 4, 3, 2, 2, 1];
        let rects = squarify(&sizes, AREA);
        let total: u64 = sizes.iter().sum();
        for (r, &s) in rects.iter().zip(&sizes) {
            let expected = 600.0 * 400.0 * s as f32 / total as f32;
            assert!((r.w * r.h - expected).abs() < 1.0, "{r:?} vs {expected}");
            assert!(r.x >= -0.01 && r.y >= -0.01 && r.x + r.w <= 600.01 && r.y + r.h <= 400.01);
        }
    }

    #[test]
    fn rectangles_do_not_overlap() {
        let sizes = [50u64, 20, 10, 10, 5, 3, 1, 1];
        let rects = squarify(&sizes, AREA);
        for (i, a) in rects.iter().enumerate() {
            for b in &rects[i + 1..] {
                let ox = (a.x + a.w).min(b.x + b.w) - a.x.max(b.x);
                let oy = (a.y + a.h).min(b.y + b.h) - a.y.max(b.y);
                assert!(ox <= 0.01 || oy <= 0.01, "{a:?} overlaps {b:?}");
            }
        }
    }

    #[test]
    fn empty_and_zero_inputs() {
        assert!(squarify(&[], AREA).is_empty());
        let r = squarify(&[0, 0], AREA);
        assert!(r.iter().all(|r| r.w == 0.0));
        let r = squarify(&[10, 0], AREA);
        assert!((r[0].w * r[0].h - 240_000.0).abs() < 1.0);
        assert_eq!(r[1].w * r[1].h, 0.0);
    }
}
