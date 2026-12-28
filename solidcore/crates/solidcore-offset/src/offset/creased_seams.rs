//! Not upstream (tangency-labs/solidcraft#42136): a wall that closes on itself at a corner, cut
//! in two for the offset.
//!
//! A sketch curve that comes back to its start at an angle (an open spline whose ends meet, the
//! outline of a drop) extrudes, sweeps or lofts to one face that closes along one edge, and the
//! face turns a corner there. A sharp offset has to take the face on past that edge on both of
//! its sides and trim each side where they meet. The executive's mates join two faces: on one
//! face both sides are the same offset, and its closed surface is not taken on past its own
//! seam, so every such body was refused.
//!
//! Cut in two half-way round, the wall is two faces that meet at the corner like any others, and
//! along a line where they run on into each other. Each half gets the part of the surface it
//! covers ([`shrink_geometry_with_notifications`]), which no longer closes. The cut moves no
//! point of the body; the offset keeps it as an edge, for the two halves' offsets are two
//! surfaces.
//!
//! A seam the face runs over smoothly (a cylinder's, a closed spline's) is no corner, and its
//! face stays whole.

use crate::error::{EntityRef, Result};
use crate::kernel::Kernel;
use crate::nurbs::b_spline_surface::p1::SurfParamType;
use crate::topology::brep::p1::faces;
use crate::topology::brep::p10::merge_curves_on_surface;
use crate::topology::brep::p3::{brep_copy, with_kernel_callbacks};
use crate::topology::edge;
use crate::topology::face::p1::shrink_geometry_with_notifications;
use crate::topology::face::p4 as face;
use crate::topology::loopuse::notify_ref;
use crate::topology::vertex::is_seam_edge;
use crate::topology::{Brep, EdgeId, FaceId};

/// The angle in degrees up to which a face runs over its seam smoothly.
const SMOOTH_DEG: f64 = 0.1;

/// A copy of `b` with each face that closes on itself at a corner cut in two ([module](self));
/// `None` when `b` has no such face.
///
/// # Errors
///
/// Those of the copy, of the queries of the faces' seams and surfaces, and of the cut.
pub fn cut_at_creased_seams(k: &mut Kernel, b: &mut Brep) -> Result<Option<Brep>> {
    let mut creased = Vec::new();
    for (i, f) in faces(b, None)?.into_iter().enumerate() {
        if closes_at_a_corner(k, b, f)? {
            creased.push(i);
        }
    }
    if creased.is_empty() {
        return Ok(None);
    }
    let mut cut = brep_copy(k, b)?;
    // (the copy lists its faces in the body's order)
    let listed = faces(&cut, None)?;
    let mut any = false;
    for f in creased.into_iter().filter_map(|i| listed.get(i).copied()) {
        k.check_cancelled("offset::creased_seams")?;
        any |= cut_half_way(k, &mut cut, f)?;
    }
    Ok(any.then_some(cut))
}

/// Whether `f` meets itself at an angle along an edge.
fn closes_at_a_corner(k: &Kernel, b: &mut Brep, f: FaceId) -> Result<bool> {
    for e in face::edges(b, f, None, false, None)? {
        if is_seam_edge(b, e)? && !edge::is_tangent_edge(k, b, e, SMOOTH_DEG, false)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Cuts `f` along the line of its surface half-way round from its seam; whether it is cut.
fn cut_half_way(k: &mut Kernel, b: &mut Brep, f: FaceId) -> Result<bool> {
    let tol = b.tolerance();
    let Some(surface) = b.face(f)?.surface.clone() else {
        return Ok(false);
    };
    let domain = surface.natural_uv_domain_with_nurb(k)?;
    let closes = |along| surface.is_closed(k, &domain, along, Some(tol), false);
    let (along, round) = if closes(SurfParamType::U)?.0 {
        (SurfParamType::U, domain.u_interval())
    } else if closes(SurfParamType::V)?.0 {
        (SurfParamType::V, domain.v_interval())
    } else {
        return Ok(false);
    };
    let line = surface
        .create_iso_parametric_curve(k, along, round.mid(), 0.0, Some(&domain), false)?
        .curve;
    let editing = b.editing_enabled();
    let doing = k.context.doing_boolean();
    b.set_editing_enabled(true);
    k.context.set_doing_boolean(true);
    let made = with_kernel_callbacks(k, b, |k, b, env| {
        let curve_ref = |e: EdgeId, _: i64| notify_ref(EntityRef::Edge(e));
        let curves = [line];
        merge_curves_on_surface(k, b, env, &curve_ref, f, tol, &curves, None, false)
    });
    b.set_editing_enabled(editing);
    k.context.set_doing_boolean(doing);
    b.refresh_cached_topology();
    let (made, _) = made?;
    if made.is_empty() {
        return Ok(false);
    }
    with_kernel_callbacks(k, b, |k, b, env| {
        for half in std::iter::once(&f).chain(&made) {
            shrink_geometry_with_notifications(k, b, *half, env)?;
        }
        Ok(())
    })?;
    Ok(true)
}
