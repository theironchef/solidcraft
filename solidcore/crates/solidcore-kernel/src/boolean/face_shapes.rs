//! Not upstream (tangency-labs/solidcraft#35333): what the surfaces of a B-rep's faces are, kept
//! from one face the strip check ([`super::wall_strips`]) asks about to the next.
//!
//! The check compares a face with every face of the other operand, and the kinds, axes, radii and
//! directions of the surfaces rule nearly every one out. Reading those from the face records
//! again for each classified face made a cut of `n` holes read `n` times `n` surfaces, each a
//! jump in memory. [`FaceShapes`] reads the surface of a face once, and again only when its
//! record was written since ([`Arena::unwritten_since`](crate::topology::Arena)). It lists the
//! faces by kind, so while no face is written a check goes only through those of the kind it
//! asks for.
//!
//! A shape is what the face's surface says now, whether it was kept or read again, and the faces
//! come in the order of the B-rep's face list. So keeping them never changes a result, only
//! speed. Off with [`Kernel::memoize_curve_caches`].

use std::collections::VecDeque;

use super::wall_strips::{cylinder, plane, Cylinder};
use crate::error::Result;
use crate::kernel::Kernel;
use crate::math::Vec3;
use crate::surface::surface::{Surface, SurfaceKind};
use crate::topology::stamped::Origin;
use crate::topology::{Brep, FaceId};

/// Most B-reps whose shapes are kept at once: the two operands, and the two before them.
const MOST_BREPS: usize = 4;

/// What the strip check reads of a face's surface before it looks at the face itself.
#[derive(Clone, Copy, Debug)]
pub(super) enum Shape {
    /// A plane: its unit normal, on either side of the material.
    Plane { normal: Vec3 },
    /// A cylinder of a positive, finite radius.
    Cylinder(Cylinder),
    /// Another plane or cone: one without a direction, or one that is no such cylinder.
    Straight,
    /// A surface of another kind, or none.
    Curved,
}

/// The kinds of [`Shape`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Plane,
    Cylinder,
    Straight,
    Curved,
}

/// How many [`Kind`]s there are.
const KINDS: usize = 4;

impl Shape {
    fn of(b: &Brep, f: FaceId) -> Result<Self> {
        if let Some((_, normal)) = plane(b, f)? {
            return Ok(Self::Plane { normal });
        }
        if let Some(cylinder) = cylinder(b, f)? {
            return Ok(Self::Cylinder(cylinder));
        }
        Ok(match b.face(f)?.surface.as_ref().map(Surface::kind) {
            Some(SurfaceKind::Plane(_) | SurfaceKind::Cone(_)) => Self::Straight,
            _ => Self::Curved,
        })
    }

    const fn kind(&self) -> Kind {
        match self {
            Self::Plane { .. } => Kind::Plane,
            Self::Cylinder(_) => Kind::Cylinder,
            Self::Straight => Kind::Straight,
            Self::Curved => Kind::Curved,
        }
    }
}

/// The shapes of the faces of the B-reps a kernel last asked about.
#[derive(Debug, Default)]
pub(crate) struct FaceShapes {
    kept: VecDeque<BrepShapes>,
}

/// The shapes of one B-rep value's faces.
#[derive(Debug)]
struct BrepShapes {
    of: Origin,
    /// By face index: how many writes the face arena had had when the face was read (every face
    /// was written once to be there, so 0 is a face not read yet), and its kind and shape.
    marks: Vec<u64>,
    kinds: Vec<Kind>,
    shapes: Vec<Shape>,
    /// The faces of each [`Kind`] in face list order, and the write counts of the faces and of
    /// the face list they were listed at.
    listed: [Vec<FaceId>; KINDS],
    listed_at: Option<(u64, u64)>,
}

impl BrepShapes {
    const fn new(of: Origin) -> Self {
        Self {
            of,
            marks: Vec::new(),
            kinds: Vec::new(),
            shapes: Vec::new(),
            listed: [const { Vec::new() }; KINDS],
            listed_at: None,
        }
    }

    /// Lists the faces of `b` as they are now: nothing to do while no face was written, and
    /// otherwise only the faces written since they were read are read again.
    fn list(&mut self, k: &Kernel, b: &Brep) -> Result<()> {
        let now = (b.faces_write_stamp().1, b.face_list_writes());
        if self.listed_at == Some(now) {
            return Ok(());
        }
        self.listed_at = None;
        self.listed.iter_mut().for_each(Vec::clear);
        let slots = b.faces().slot_count();
        self.marks.resize(slots, 0);
        self.kinds.resize(slots, Kind::Curved);
        self.shapes.resize(slots, Shape::Curved);
        for &g in b.face_list() {
            let at = g.index() as usize;
            let (Some(mark), Some(kind)) = (self.marks.get_mut(at), self.kinds.get_mut(at)) else {
                // (an id past the arena is no face's: reading it says so)
                b.face(g)?;
                continue;
            };
            if !b.faces().unwritten_since(g, *mark) {
                k.work_counters.add_strip_surface_read();
                let shape = Shape::of(b, g)?;
                *mark = b.faces().write_count();
                *kind = shape.kind();
                if let Some(kept) = self.shapes.get_mut(at) {
                    *kept = shape;
                }
            }
            if let Some(faces) = self.listed.get_mut(*kind as usize) {
                faces.push(g);
            }
        }
        self.listed_at = Some(now);
        Ok(())
    }
}

/// `f` on the kernel's [`FaceShapes`], made empty where the kernel holds none yet. They are
/// borrowed while `f` runs, so `f` computes nothing on the kernel.
fn with_memo<R>(k: &Kernel, f: impl FnOnce(&mut FaceShapes) -> R) -> R {
    let mut slot = k.caches.face_shapes_memo.borrow_mut();
    if !slot.as_ref().is_some_and(|m| m.is::<FaceShapes>()) {
        *slot = Some(Box::new(FaceShapes::default()));
    }
    let mut fresh = FaceShapes::default();
    let memo = slot
        .as_mut()
        .and_then(|m| m.downcast_mut::<FaceShapes>())
        .unwrap_or(&mut fresh);
    f(memo)
}

/// The faces of `b` of kind `kind` that `pick` has an answer for, with it, in face list order.
///
/// # Errors
///
/// Those of reading the faces.
pub(super) fn faces_of_kind<T>(
    k: &Kernel,
    b: &Brep,
    kind: Kind,
    mut pick: impl FnMut(&Shape) -> Option<T>,
) -> Result<Vec<(FaceId, T)>> {
    let mut found = Vec::new();
    if !k.memoize_curve_caches {
        for &g in b.face_list() {
            k.work_counters.add_strip_surface_read();
            let shape = Shape::of(b, g)?;
            if shape.kind() == kind {
                found.extend(pick(&shape).map(|picked| (g, picked)));
            }
        }
        return Ok(found);
    }
    let kept = with_memo(k, |memo| {
        let at = memo.kept.iter().position(|kept| kept.of == *b.origin())?;
        memo.kept.remove(at)
    });
    let mut shapes = kept.unwrap_or_else(|| BrepShapes::new(b.origin().clone()));
    shapes.list(k, b)?;
    for &g in shapes.listed.get(kind as usize).into_iter().flatten() {
        if let Some(shape) = shapes.shapes.get(g.index() as usize) {
            found.extend(pick(shape).map(|picked| (g, picked)));
        }
    }
    // (the last one asked about goes to the back, the one not asked about for longest away)
    with_memo(k, |memo| {
        if memo.kept.len() >= MOST_BREPS {
            memo.kept.pop_front();
        }
        memo.kept.push_back(shapes);
    });
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::Point3;
    use crate::primitive::api_primitives::{create_box, create_cylinder, create_sphere};

    const ALL: [Kind; KINDS] = [Kind::Plane, Kind::Cylinder, Kind::Straight, Kind::Curved];

    /// The faces of each kind of `b` with their shapes, as text.
    fn listed(k: &Kernel, b: &Brep) -> Vec<String> {
        ALL.iter()
            .map(|&kind| {
                let faces = faces_of_kind(k, b, kind, |shape| Some(*shape)).unwrap();
                format!("{kind:?} {faces:?}")
            })
            .collect()
    }

    /// The kept shapes of `b` are those its faces have now, and the surfaces read for it.
    fn assert_as_read(k: &mut Kernel, b: &Brep) -> u64 {
        let before = k.work_counters.strip_surface_reads();
        let kept = listed(k, b);
        let read = k.work_counters.strip_surface_reads() - before;
        k.memoize_curve_caches = false;
        assert_eq!(kept, listed(k, b));
        k.memoize_curve_caches = true;
        read
    }

    #[test]
    fn a_surface_is_read_again_only_after_its_face_was_written() {
        let mut k = Kernel::default();
        let at = Point3::new(1.0, 2.0, 3.0);
        let mut b = create_cylinder(&mut k, at, 0.5, 1.0).unwrap();
        let ball = create_sphere(&mut k, at, 0.7).unwrap();
        let faces: Vec<FaceId> = b.face_list().to_vec();
        assert_eq!(faces.len(), 3);
        assert_eq!(assert_as_read(&mut k, &b), 3);
        assert_eq!(assert_as_read(&mut k, &b), 0);

        // each face in turn gets the ball's surface
        let round = ball.face(ball.face_list()[0]).unwrap();
        for &f in &faces {
            b.face_mut(f).unwrap().surface.clone_from(&round.surface);
            assert_eq!(assert_as_read(&mut k, &b), 1);
        }
        assert_eq!(
            faces_of_kind(&k, &b, Kind::Curved, |_| Some(()))
                .unwrap()
                .len(),
            3
        );

        // a face without a surface, and one that is gone
        b.face_mut(faces[1]).unwrap().surface = None;
        assert_eq!(assert_as_read(&mut k, &b), 1);
        assert!(b.remove_face_record(faces[0]).is_ok());
        assert_eq!(assert_as_read(&mut k, &b), 0);
        assert_eq!(b.face_list().len(), 2);
    }

    #[test]
    fn two_values_never_share_their_shapes() {
        let mut k = Kernel::default();
        let at = Point3::new(1.0, 2.0, 3.0);
        let cylinder = create_cylinder(&mut k, at, 0.5, 1.0).unwrap();
        let mut copy = cylinder.clone_for_trial().unwrap();
        assert_eq!(assert_as_read(&mut k, &cylinder), 3);
        assert_eq!(assert_as_read(&mut k, &copy), 3);
        copy.face_mut(copy.face_list()[0]).unwrap().surface = None;
        assert_eq!(assert_as_read(&mut k, &copy), 1);
        assert_eq!(assert_as_read(&mut k, &cylinder), 0);

        // more B-reps than are kept: the first is read again
        for _ in 0..MOST_BREPS {
            let cube = create_box(&mut k, at, 1.0, 1.0, 1.0).unwrap();
            assert_eq!(assert_as_read(&mut k, &cube), 6);
        }
        assert_eq!(with_memo(&k, |memo| memo.kept.len()), MOST_BREPS);
        assert_eq!(assert_as_read(&mut k, &cylinder), 3);
    }
}
