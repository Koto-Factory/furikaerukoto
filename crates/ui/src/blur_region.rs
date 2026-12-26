//! The shape of the blur behind the save popup (ADR 0026): a rounded
//! rectangle as whole-pixel rectangles, the only thing a Wayland region can
//! hold.

/// The rectangles (`x, y, width, height`, flattened) that cover a rounded
/// `width` × `height` card with corner `radius`, scaled by `scale` around
/// its centre. They never reach outside the card or the unscaled surface.
#[must_use]
pub fn rounded_region(width: i32, height: i32, radius: i32, scale: f64) -> Vec<i32> {
    let (w, h) = (f64::from(width) * scale, f64::from(height) * scale);
    let r = f64::from(radius) * scale;
    let (cx, cy) = (f64::from(width) / 2.0, f64::from(height) / 2.0);
    let mut rects: Vec<i32> = Vec::new();
    for y in 0..height {
        // The row's edge farther from the middle decides, so the whole row
        // is inside the card.
        let reach = (f64::from(y) - cy).abs().max((f64::from(y + 1) - cy).abs());
        if reach > h / 2.0 {
            continue;
        }
        let into_corner = (reach - (h / 2.0 - r)).max(0.0);
        let inset = r - (r * r - into_corner * into_corner).max(0.0).sqrt();
        #[allow(clippy::cast_possible_truncation)] // within 0..=width
        let left = (cx - w / 2.0 + inset).ceil().max(0.0) as i32;
        let row_width = width - 2 * left;
        if row_width <= 0 {
            continue;
        }
        match rects.as_mut_slice() {
            // Same width as the row above: one taller rectangle.
            [.., x, _, _, rows] if *x == left => *rows += 1,
            _ => rects.extend([left, y, row_width, 1]),
        }
    }
    rects
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rects(width: i32, height: i32, radius: i32, scale: f64) -> Vec<[i32; 4]> {
        rounded_region(width, height, radius, scale)
            .chunks(4)
            .map(|r| r.try_into().expect("four numbers per rectangle"))
            .collect()
    }

    #[test]
    fn square_corners_are_one_rectangle() {
        assert_eq!(rects(400, 128, 0, 1.0), [[0, 0, 400, 128]]);
    }

    #[test]
    fn rows_cover_the_full_height_once_and_the_middle_the_full_width() {
        let rects = rects(400, 128, 24, 1.0);
        let mut y = 0;
        for r in &rects {
            assert_eq!(r[1], y, "no gap and no overlap");
            y += r[3];
        }
        assert_eq!(y, 128);
        assert!(rects.contains(&[0, 24, 400, 80]), "{rects:?}");
    }

    #[test]
    fn every_corner_stays_inside_the_rounded_card() {
        for scale in [0.9, 0.95, 1.0] {
            let (w, h, r) = (400.0 * scale, 128.0 * scale, 24.0 * scale);
            for [x, y, rw, rh] in rects(400, 128, 24, scale) {
                for (px, py) in [(x, y), (x + rw, y), (x, y + rh), (x + rw, y + rh)] {
                    // Distance from the centre, beyond the straight edges.
                    let dx = ((f64::from(px) - 200.0).abs() - (w / 2.0 - r)).max(0.0);
                    let dy = ((f64::from(py) - 64.0).abs() - (h / 2.0 - r)).max(0.0);
                    assert!(dx.hypot(dy) <= r + 1e-6, "({px}, {py}) at {scale}");
                }
            }
        }
    }

    #[test]
    fn is_symmetric() {
        for [x, _, w, _] in rects(400, 128, 24, 0.95) {
            assert_eq!(x, 400 - (x + w));
        }
    }

    #[test]
    fn an_overshoot_stays_on_the_surface() {
        for [x, y, w, h] in rects(400, 128, 24, 1.05) {
            assert!(x >= 0 && y >= 0 && x + w <= 400 && y + h <= 128);
        }
    }

    #[test]
    fn nothing_to_blur_gives_no_rectangles() {
        assert_eq!(rects(400, 128, 24, 0.0).len(), 0);
        assert_eq!(rects(0, 128, 24, 1.0).len(), 0);
    }
}
