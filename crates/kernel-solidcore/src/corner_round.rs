//! Flat faces moved where they, or the rounds at their feet, run out onto the rounding of an outer
//! corner (#16276).
//!
//! A pocket's wall can end on the rounding of the body's corner, or exactly where that rounding
//! starts: there the wall's plane holds the rounding's axis, and four faces meet at the end of the
//! wall, the side and the rounding smoothly. Moved one way the wall ends on the side, the other way
//! on the rounding, so an edge has to come or go with the move, and the kernel's local operation,
//! which keeps every edge, refuses it. A round at the wall's foot can't be made again where it
//! would end on the rounding. With the corner sharp both end on a flat side, wherever they go.
//! [`past_a_corner_round`] takes the rounding off, lets the caller move the faces, and cuts the
//! corner round again.

use cad_geom::axis_geom::is_square_to;
use cad_geom::corner_wedge::corner_wedge;
use solidcore_record::Vec3;
use solidcraft_geom::prelude::*;
use solidcraft_smlib::sweeps::Curve;

use crate::body::Body;
use crate::history::{Change, FaceOrigin, FaceProv, faces_of};
use crate::surface_kind::{FaceSurface, face_surface};
use crate::swept_face::unless_stopped;
use crate::{BoolOp, Result, record};

/// How closely the volume of the body with its corner cut round again agrees with the body's.
const SAME_SHARE: f64 = 1e-9;
/// The most cosine between two directions square to each other.
const SQUARE: f64 = 1e-9;

/// `body` with its faces `faces` moved by `moved`, which is given the body with the corners made
/// sharp that one of them, or a round beside one, runs out onto the roundings of. `None` where there
/// is no such corner, where cutting them round again would not give `body` back, or where `moved`
/// refuses that body too.
///
/// # Errors
/// A stop.
pub(crate) fn past_a_corner_round(body: &Body, faces: &[usize], moved: impl Fn(&Body) -> Result<Body>) -> Result<Option<Body>> {
    let corners = corners_run_onto(body, faces);
    if let Some(made) = with_sharp(body, &corners, &moved)? {
        return Ok(Some(made));
    }
    // (one that does not come off, or whose place something else is in, may not be in the way)
    if corners.len() > 1 {
        for corner in &corners {
            if let Some(made) = with_sharp(body, std::slice::from_ref(corner), &moved)? {
                return Ok(Some(made));
            }
        }
    }
    Ok(None)
}

/// `body` with `corners` made sharp, changed by `moved`, and the corners cut round again.
fn with_sharp(body: &Body, corners: &[Corner], moved: &impl Fn(&Body) -> Result<Body>) -> Result<Option<Body>> {
    if corners.is_empty() {
        return Ok(None);
    }
    let mut wedges = Vec::new();
    for corner in corners {
        let Some(wedge) = wedge_of(body, corner)? else { return Ok(None) };
        wedges.push(wedge);
    }
    let rounds: Vec<usize> = corners.iter().map(|c| c.round).collect();
    let taken_off = crate::delete_faces(body, &rounds).and_then(|sharp| crate::delete_face::grown_faces_whole(body, sharp));
    let Some(sharp) = unless_stopped(taken_off)? else { return Ok(None) };
    // (a rib or another part of the body in a wedge's way would come off with it)
    let counts = record::counts(&[body]);
    let Some(same) = round_again(&sharp, &wedges, &counts)? else { return Ok(None) };
    let volume = |b: &Body| unless_stopped(b.measured_volume());
    let (Some(before), Some(after)) = (volume(body)?, volume(&same)?) else { return Ok(None) };
    if (after - before).abs() > SAME_SHARE * before || same.shell_count() != body.shell_count() {
        return Ok(None);
    }
    let Some(moved) = unless_stopped(moved(&sharp))? else { return Ok(None) };
    let moved = record::after(moved, &sharp, &counts);
    // The one round face of a wedge is the rounding again; its flat ones cut nothing.
    for (wedge, &round) in wedges.iter_mut().zip(&rounds) {
        let named = (0..wedge.face_count())
            .map(|f| match wedge.planar_face(f) {
                None => FaceProv { origins: vec![FaceOrigin::Face { operand: 0, face: round }], change: Change::Modified },
                Some(_) => FaceProv { origins: Vec::new(), change: Change::Generated },
            })
            .collect();
        *wedge = record::attach(wedge.clone(), &counts, Some(named), &[]);
    }
    let Some(made) = round_again(&moved, &wedges, &counts)? else { return Ok(None) };
    Ok((made.shell_count() == body.shell_count()).then_some(made))
}

/// `sharp` with each of `wedges` cut off, its history over the operands with `counts` faces and edges
/// that the histories of `sharp` and the wedges are over.
/// `None` where a cut is refused or leaves nothing.
fn round_again(sharp: &Body, wedges: &[Body], counts: &[(usize, usize)]) -> Result<Option<Body>> {
    let mut now = sharp.clone();
    for wedge in wedges {
        let Some(Some(cut)) = unless_stopped(crate::boolean(&now, wedge, BoolOp::Cut))? else { return Ok(None) };
        let history = match (cut.history(), now.history(), wedge.history()) {
            (Some(own), Some(first), Some(second)) => crate::boolean_record::composed(own.clone().over(&[first, second])),
            _ => None,
        };
        now = cut.with_checked_history(history, counts);
    }
    Ok(Some(now))
}

/// The rounding of an outer corner between two flat sides.
struct Corner {
    /// Its face.
    round: usize,
    origin: Vec3,
    axis: Vec3,
    radius: f64,
    /// The unit normals of the two sides, out of the body.
    sides: [Vec3; 2],
}

/// The rounded corners that the flat ones among `faces` run out onto, or a curved face beside one of
/// these, or a flat face beside that. Not one with a side or an end among `faces`: its rounding moves along.
fn corners_run_onto(body: &Body, faces: &[usize]) -> Vec<Corner> {
    let tol = body.tolerance();
    let edges: Vec<Vec<usize>> = body.record().edges.iter().map(faces_of).collect();
    let beside = |f: usize| edges.iter().filter(move |sides| sides.contains(&f)).flatten().copied().filter(move |&g| g != f);
    let flat = |f: usize| body.planar_face(f).is_some();
    let mut near = std::collections::BTreeSet::new();
    for next in faces.iter().filter(|&&f| flat(f)).flat_map(|&f| beside(f)) {
        near.insert(next);
        if !flat(next) {
            // (a foot that ends just where the rounding starts meets it in a point only: the wall
            // it stands at has the edge there)
            for end in beside(next) {
                near.insert(end);
                if flat(end) {
                    near.extend(beside(end));
                }
            }
        }
    }
    let corner = |round: usize| {
        let FaceSurface::Cylinder { origin, axis, radius } = face_surface(body, round)? else { return None };
        let axis = axis.vec();
        let around: std::collections::BTreeSet<usize> = beside(round).collect();
        // The flat faces it runs into smoothly with the axis inside them: an outer corner's.
        let mut sides = Vec::new();
        for f in around {
            let Some(plane) = body.planar_face(f) else { continue };
            let way = plane.normal();
            let square = is_square_to(way, axis, SQUARE);
            let side = square && (plane.height(origin) + radius).abs() <= tol;
            if faces.contains(&f) && (side || !square) {
                return None;
            }
            if side {
                sides.push(way);
            }
        }
        let &[a, b] = sides.as_slice() else { return None };
        Some(Corner { round, origin, axis, radius, sides: [a, b] })
    };
    near.into_iter().filter(|f| !faces.contains(f)).filter_map(corner).collect()
}

/// What the rounding of `corner` leaves out between its two sides, past the body at both ends, so
/// that a corner that grows with the move is rounded all along.
fn wedge_of(body: &Body, corner: &Corner) -> Result<Option<Body>> {
    let &Corner { origin, axis, radius, sides: [to_a, to_b], .. } = corner;
    let Some([low, high]) = unless_stopped(crate::measure::levels_along_direction(body, origin, axis))? else { return Ok(None) };
    let past = high - low;
    let foot = origin + axis * (low - past);
    let Some(taken) = corner_wedge(foot, to_a, to_b, radius) else { return Ok(None) };
    let p = |v: Vec3| [v.x, v.y, v.z];
    let arc = Curve::Arc { center: p(foot), axis: p(taken.about), reference: p(to_b), radius, start: 0.0, end: taken.sweep };
    let sharp = p(taken.corner);
    let outline = [Curve::Line { start: p(taken.on_a), end: sharp }, Curve::Line { start: sharp, end: p(taken.on_b) }, arc];
    unless_stopped(crate::smlib_sweeps::extrude_loops(&outline, axis, 3.0 * past))
}
