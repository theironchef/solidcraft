//! What a rounding takes off an outer corner of two flat sides, seen along the corner.

use cad_values::Vec3;

use crate::det;
use crate::vec_geom::Vec3Geom;

/// The least that the two sides of a corner turn, as one plus the cosine between their normals:
/// sides that run back on each other have no corner.
const LEAST_TURN: f64 = 1e-3;

/// The outline of what a rounding of an outer corner takes off, square to the corner's edge: from
/// `on_a` straight to the sharp `corner`, on to `on_b`, and back along the rounding.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CornerWedge {
    /// Where the rounding runs into the first side.
    pub on_a: Vec3,
    /// Where the two sides would meet.
    pub corner: Vec3,
    /// Where the rounding runs into the second side.
    pub on_b: Vec3,
    /// The unit direction that the arc from `on_b` to `on_a` turns about, right-handed.
    pub about: Vec3,
    /// How far that arc turns, in radians: more than 0 and less than π.
    pub sweep: f64,
}

/// The wedge that a rounding of `radius` about the axis through `center` leaves out between two
/// flat sides with the unit normals `to_a` and `to_b`, both square to the axis and out of the body.
/// `None` for sides that are level or run back on each other.
#[must_use]
pub fn corner_wedge(center: Vec3, to_a: Vec3, to_b: Vec3, radius: f64) -> Option<CornerWedge> {
    let cosine = to_a.dot(to_b);
    if cosine < LEAST_TURN - 1.0 {
        return None;
    }
    let across = to_b.cross(to_a);
    Some(CornerWedge {
        on_a: center + to_a * radius,
        // (on the bisector, `radius` above each side's parallel through the centre)
        corner: center + (to_a + to_b) * (radius / (1.0 + cosine)),
        on_b: center + to_b * radius,
        about: across.normalized()?,
        sweep: det::atan2(across.length(), cosine),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A square corner, one of 60 degrees and one of 120: the sharp corner lies at the radius over
    /// the cosine of half the turn, on both sides, and the arc turns as far as the normals do.
    #[test]
    fn the_wedge_of_a_corner_ends_where_the_rounding_does() {
        use std::f64::consts::PI;
        let center = Vec3::new(3.0, -2.0, 5.0);
        for turn in [PI / 3.0, PI / 2.0, 2.0 * PI / 3.0] {
            let (a, b) = (Vec3::X, Vec3::new(det::cos(turn), det::sin(turn), 0.0));
            let w = corner_wedge(center, a, b, 4.0).unwrap();
            assert!((w.sweep - turn).abs() < 1e-15, "{turn}: {}", w.sweep);
            assert!(
                (w.about + Vec3::Z).length() < 1e-15,
                "{turn}: {:?}",
                w.about
            );
            assert!(
                ((w.corner - center).length() - 4.0 / det::cos(turn / 2.0)).abs() < 1e-14,
                "{turn}: {:?}",
                w.corner
            );
            for (n, on) in [(a, w.on_a), (b, w.on_b)] {
                assert!((on - (center + n * 4.0)).length() < 1e-15, "{turn}: {on:?}");
                assert!(
                    ((w.corner - on).dot(n)).abs() < 1e-14,
                    "{turn}: {:?}",
                    w.corner
                );
            }
        }
    }

    /// One flat side has no corner in it, nor have the two sides of a sheet.
    #[test]
    fn level_and_opposite_sides_have_no_wedge() {
        assert_eq!(corner_wedge(Vec3::ZERO, Vec3::X, Vec3::X, 4.0), None);
        assert_eq!(corner_wedge(Vec3::ZERO, Vec3::X, -Vec3::X, 4.0), None);
    }
}
