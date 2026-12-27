//! The walls of a Shell to the outside, or to both sides.
//!
//! The kernel is told which faces to move by a point on each. Where two solids of one body touch
//! (they come so from a STEP file), two faces lie on each other, and a point there names only one
//! of them: the other's wall was left out, without a message (#41893). A point names one face of
//! a solid on its own, so each solid of such a body gets its own walls. They are then joined,
//! since the walls of one go into the solid beside it.

use super::*;
use crate::lineage::Operand;
use kernel::history::FaceOrigin;

/// The two bodies the shell is the difference of.
pub(super) struct Walls {
    /// The body with its faces moved out, but the open ones.
    pub outer: Traced,
    /// The space inside the walls, carried on out of the open faces.
    pub cavity: Traced,
}

/// The walls of a Shell of `mb`, open at the faces the points `open` name: the other faces moved
/// `out` for the outside of the walls and `inn` into the body for their inside (0: the walls are
/// all outside), and the open ones out of the way by `past`.
pub(super) fn walls(mb: &ModelBody, open: &[Vec3], [out, inn]: [f64; 2], past: f64) -> Result<Walls> {
    if let Some(walls) = of_touching_solids(mb, open, [out, inn], past)? {
        return Ok(walls);
    }
    // Each pick's face found once, not again for every sample (#28161: up to 4096 picks); a pick
    // on no face still matches a sample on none.
    let face_at = |p: &Vec3| crate::appearance::face_index_at(mb, *p);
    let open_faces: std::collections::HashSet<Option<usize>> = open.iter().map(face_at).collect();
    let moved: Vec<Vec3> = face_samples(mb).into_iter().filter(|p| !open_faces.contains(&face_at(p))).collect();
    let outer = Traced::step(kernel::offset_faces(&mb.body, &moved, out)?, &[&mb.traced()]);
    let inside = inside(mb);
    let cavity = if inn > 0.0 {
        let moved = kernel::offset_faces(&mb.body, &moved, -inn).map_err(|e| both_shell_refusal(mb, open, inn, e))?;
        Traced::step(moved, &[&inside])
    } else {
        inside
    };
    Ok(Walls { outer, cavity: opened(cavity, open, past)? })
}

/// `mb` as the cavity: its faces are the shell's inner walls, named after the faces they offset.
fn inside(mb: &ModelBody) -> Traced {
    mb.before_as(Operand::Inner(mb.name.clone()))
}

/// `cavity` with its faces at `open` out of the way by `past` (none: it stays sealed inside).
fn opened(cavity: Traced, open: &[Vec3], past: f64) -> Result<Traced> {
    if open.is_empty() {
        return Ok(cavity);
    }
    Ok(Traced::step(kernel::offset_faces(&cavity.body, open, past)?, &[&cavity]))
}

/// [`walls`] made for each solid of `mb` on its own; `None` where no two of them can touch, their
/// exact boxes apart.
fn of_touching_solids(mb: &ModelBody, open: &[Vec3], [out, inn]: [f64; 2], past: f64) -> Result<Option<Walls>> {
    let solids = mb.body.lumps()?;
    if solids.len() < 2 || kernel::overlapping_piece_pairs(&solids).is_empty() {
        return Ok(None);
    }
    let picked: Option<Vec<(usize, Vec3)>> = open.iter().map(|&p| Some((crate::appearance::face_index_at(mb, p)?, p))).collect();
    // (a pick on no face is the kernel's to refuse)
    let Some(picked) = picked else { return Ok(None) };
    let (whole, inside) = (mb.traced(), inside(mb));
    let (mut grown, mut cavities) = (Vec::new(), Vec::new());
    for solid in solids {
        let Some(history) = solid.history() else { return Ok(None) };
        let faces: Vec<Option<usize>> = history.faces.iter().map(|f| of_body(&f.origins)).collect();
        let (open_faces, open_here): (std::collections::HashSet<usize>, Vec<Vec3>) =
            picked.iter().filter(|(face, _)| faces.contains(&Some(*face))).copied().unzip();
        let mut moved = Vec::new();
        for (face, of) in faces.iter().enumerate() {
            if !of.is_some_and(|f| open_faces.contains(&f)) {
                moved.push(solid.point_inside_face(face)?);
            }
        }
        let (mut outer, mut cavity) = (Traced::step(solid.clone(), &[&whole]), Traced::step(solid, &[&inside]));
        // (a solid open at every face has no wall)
        if !moved.is_empty() {
            outer = Traced::step(kernel::offset_faces(&outer.body, &moved, out)?, &[&outer]);
            if inn > 0.0 {
                let inner = kernel::offset_faces(&cavity.body, &moved, -inn).map_err(|e| both_shell_refusal(mb, open, inn, e))?;
                cavity = Traced::step(inner, &[&cavity]);
            }
        }
        grown.push(outer);
        cavities.push(opened(cavity, &open_here, past)?);
    }
    let joined = |parts: &[Traced]| union_all(&parts.iter().collect::<Vec<_>>());
    // (with no face moved, the cavity is the body itself, its solids as they are)
    let cavity = if inn > 0.0 || !open.is_empty() { joined(&cavities)? } else { inside };
    Ok(Some(Walls { outer: joined(&grown)?, cavity }))
}

/// The face of the body that a face of one of its solids is.
fn of_body(origins: &[FaceOrigin]) -> Option<usize> {
    origins.iter().find_map(|o| if let FaceOrigin::Face { face, .. } = *o { Some(face) } else { None })
}
