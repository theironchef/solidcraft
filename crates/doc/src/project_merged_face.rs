//! The outline of a sketched face that has become part of a wider one (#14525).
//!
//! 0.30.1's kernel could leave two flush faces apart: a rib joined to a wall ended a hair off the
//! wall's own end. A sketch on the rib's end, and the cut made from it, then meant the rib alone.
//! Built today the two ends are one face, which answers to the rib's name as an alias, so its
//! whole outline would hand the cut the wall as well.
//!
//! Such a face is an extrude's cap, and the sides that extrude made still bound its part of the
//! wider face. Where they leave one gap, and the extrude's own sketch has the straight line that
//! ran there, that line closes the part: every point of it is known exactly. The feet of posts and
//! the rims of holes that lie in the part belong to it too. A part that cannot be told this way
//! is not guessed.

use std::collections::BTreeSet;

use cad_values::{Plane, Vec2};
use solidcraft_geom::prelude::*;
use solidcraft_sketch::{CurveKind, LinkGeom, LinkKind};

use super::Resolved;
use crate::{Document, FaceAnchor, FeatureKind, ModelState};

/// A piece of a face's outline, with the name of its edge.
type Named<'a> = (&'a LinkGeom, &'a String);

/// What a sketch on a face of the old kernel is given of the face it finds.
pub(super) enum Part {
    /// The face is still the one that was sketched on.
    Whole,
    /// The outline of the sketched face alone, and the names of its edges (none for the line that
    /// closes it).
    Own(Vec<LinkGeom>, Vec<String>),
    /// The same, without an inner outline of the wider face that lies across that line, or that
    /// can't be placed on one side of it.
    OwnLess(Vec<LinkGeom>, Vec<String>),
    /// The face is part of a wider one now, and which part can't be told exactly.
    Unknown,
}

/// The part of the face `resolved` projects onto `plane` that the sketch's attachment `anchor`
/// names, for a design of 0.30.1's kernel ([`FaceAnchor::old_kernel_frame`]). A sketch made since
/// is attached to the wider face by that face's own name and keeps all of it.
pub(super) fn sketched_part(doc: &Document, st: &ModelState, plane: &Plane, kind: LinkKind, anchor: &FaceAnchor, resolved: &Resolved) -> Part {
    let (true, LinkKind::Project, Some(face)) = (anchor.old_kernel_frame, kind, resolved.face_index) else { return Part::Whole };
    // The body `resolved` counts its faces on: a piece split off the attached one may hold the face.
    let Some(body) = doc.anchored_body(st, &anchor.target) else { return Part::Whole };
    let names = crate::naming::names(body);
    let written = crate::persistent_name::written_now(&anchor.target.name);
    let (Some(now), Some(info)) = (names.faces.get(face), names.info.get(face)) else { return Part::Whole };
    if now.as_str() == &*written || !info.aliases.iter().any(|alias| alias.as_str() == &*written) {
        return Part::Whole;
    }
    let tolerance = (body.body.size() * 1e-7).max(1e-6);
    match own_outline(doc, st, plane, &written, now, resolved, tolerance) {
        Some((geom, edges, true)) => Part::Own(geom, edges),
        Some((geom, edges, false)) => Part::OwnLess(geom, edges),
        None => Part::Unknown,
    }
}

/// The outline of the cap `name` within the face `now`: the edges the cap's extrude made, closed
/// by the one line of its sketch that no edge stands for any more, and the inner outlines of the
/// face that lie in it; `false` when one of these could not be placed.
#[allow(clippy::too_many_arguments)]
fn own_outline(
    doc: &Document,
    st: &ModelState,
    plane: &Plane,
    name: &str,
    now: &str,
    resolved: &Resolved,
    tolerance: f64,
) -> Option<(Vec<LinkGeom>, Vec<String>, bool)> {
    let maker = crate::persistent_name::made_by(name)?;
    let made = format!("F{maker}:");
    if !matches!(name.strip_prefix(&made)?, "top" | "bottom" | "start") || resolved.edge_names.len() != resolved.geom.len() {
        return None;
    }
    let side = format!("{made}side:");
    let (mut geom, mut edges, mut present, mut others) = (Vec::new(), Vec::new(), BTreeSet::new(), Vec::new());
    for (piece, edge) in resolved.geom.iter().zip(&resolved.edge_names) {
        // An edge is named by its two faces; the other one is the side the extrude made, or not.
        if let Some(curve) = edge.split('|').filter(|face| *face != now).find_map(|face| face.strip_prefix(&side)) {
            present.insert(curve.to_string());
            geom.push(piece.clone());
            edges.push(edge.clone());
        } else {
            others.push((piece, edge));
        }
    }
    let (from, to) = loose_ends(&geom, tolerance)?;
    // The one curve of the cap's profile that no edge stands for: the line the two faces met in.
    let FeatureKind::Extrude { sketch, profiles, thin: None, .. } = &doc.feature(maker)?.kind else { return None };
    let drawn = st.sketch(sketch.0)?;
    let mut gone = BTreeSet::new();
    for index in crate::profile_selection_indices(drawn, profiles).ok()? {
        gone.extend(drawn.profiles.get(index)?.curve_ids().into_iter().filter(|curve| !present.contains(curve)));
    }
    let (Some(line), None) = (gone.pop_first(), gone.pop_first()) else { return None };
    let CurveKind::Line { a, b } = drawn.sketch.curves.iter().find(|curve| curve.id == line)?.kind else { return None };
    // The cap stands straight over its sketch, so on the cap the line runs where it was drawn.
    let place = |i: usize| Some(plane.to_world(plane.to_local(drawn.plane.to_world(drawn.sketch.point(i)?))));
    let (a, b) = (place(a)?, place(b)?);
    if [from, to].iter().any(|end| plane.to_world(*end).dist_to_segment(a, b) > tolerance) {
        return None;
    }
    geom.push(LinkGeom::Line(from, to));
    edges.push(String::new());
    let (mut inner, mut placed) = (Vec::new(), true);
    for outline in inner_outlines(others, [from, to], tolerance) {
        // It crosses no edge of the face, so it is in the part or out of it as a whole, unless it
        // lies across the line that closes the part.
        let pieces: Vec<LinkGeom> = outline.iter().map(|(piece, _)| (*piece).clone()).collect();
        match solidcraft_sketch::outline_lies_in(&pieces, &geom) {
            Some(true) => inner.extend(outline),
            Some(false) => {}
            None => placed = false,
        }
    }
    for (piece, edge) in inner {
        geom.push(piece.clone());
        edges.push(edge.clone());
    }
    Some((geom, edges, placed))
}

/// The pieces of `others`, each with its edge's name, in connected outlines, without the one that
/// runs on from `ends`: the rest of the wider face's own outline.
fn inner_outlines<'a>(mut others: Vec<Named<'a>>, ends: [Vec2; 2], tolerance: f64) -> Vec<Vec<Named<'a>>> {
    // Everything connected with the points `open`, added to `outline`.
    let connected = |others: &mut Vec<Named<'a>>, mut open: Vec<Vec2>, mut outline: Vec<Named<'a>>| {
        while let Some(at) = others.iter().position(|(piece, _)| ends_of(piece).iter().any(|p| open.iter().any(|q| p.dist(*q) <= tolerance))) {
            let next = others.swap_remove(at);
            open.extend(ends_of(next.0));
            outline.push(next);
        }
        outline
    };
    connected(&mut others, ends.to_vec(), Vec::new());
    let mut outlines = Vec::new();
    while let Some(first) = others.pop() {
        outlines.push(connected(&mut others, ends_of(first.0), vec![first]));
    }
    outlines
}

/// The two ends of `piece`, none for a closed curve.
fn ends_of(piece: &LinkGeom) -> Vec<Vec2> {
    match piece {
        LinkGeom::Line(a, b) | LinkGeom::Arc { a, b, .. } | LinkGeom::Conic { a, b, .. } => vec![*a, *b],
        LinkGeom::Spline { pts, periodic: false, .. } => pts.first().into_iter().chain(pts.last()).copied().collect(),
        _ => Vec::new(),
    }
}

/// The two ends at which the open chain `geom` stops, when it stops at exactly two.
fn loose_ends(geom: &[LinkGeom], tolerance: f64) -> Option<(Vec2, Vec2)> {
    let ends: Vec<Vec2> = geom.iter().flat_map(ends_of).collect();
    let mut loose = ends.iter().enumerate().filter(|(i, p)| !ends.iter().enumerate().any(|(j, q)| j != *i && p.dist(*q) <= tolerance));
    let (Some((_, from)), Some((_, to)), None) = (loose.next(), loose.next(), loose.next()) else { return None };
    Some((*from, *to))
}
