//! Pointer hit tests in screen pixels, for handles drawn over the view: whether a press lands on
//! a drawn stroke, and whether a resting pointer has moved.

use egui::Pos2;

/// Whether `p` is within `reach` pixels of the stroke from `a` to `b`.
pub fn near_segment(p: Pos2, a: Pos2, b: Pos2, reach: f32) -> bool {
    let d = b - a;
    let t = if d.length_sq() > 0.0 { ((p - a).dot(d) / d.length_sq()).clamp(0.0, 1.0) } else { 0.0 };
    p.distance(a + d * t) <= reach
}

/// Whether the pointer at `now` has moved more than `drift` pixels from `from`.
pub fn moved(from: Pos2, now: Pos2, drift: f32) -> bool {
    from.distance(now) > drift
}

#[cfg(test)]
mod tests {
    use egui::pos2;

    use super::*;

    #[test]
    fn a_press_beside_the_stroke_or_past_its_end_is_measured_to_the_nearest_point() {
        let (a, b) = (pos2(0.0, 0.0), pos2(10.0, 0.0));
        assert!(near_segment(pos2(5.0, 7.9), a, b, 8.0));
        assert!(!near_segment(pos2(5.0, 8.1), a, b, 8.0));
        assert!(!near_segment(pos2(18.5, 0.0), a, b, 8.0));
        assert!(near_segment(pos2(1.0, 1.0), a, a, 2.0));
        assert!(moved(a, pos2(4.1, 0.0), 4.0) && !moved(a, pos2(4.0, 0.0), 4.0));
    }
}
