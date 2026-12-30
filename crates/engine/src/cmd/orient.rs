//! `orient`: an STL or 3MF export writes its bodies turned and mirrored (#22654): another side on
//! the bed, turned by angles, or as the other hand of the part. Every body of the file moves by
//! the same map about the design's origin, so they keep their places to each other. The export
//! works on a copy of the bodies: the design and its timeline are not touched.

use cad_geom::affine;
use serde_json::Value;
use solidcraft_doc::{ModelBody, ModelState};

use super::print_face::{self, Laid};
use crate::params::bad;
use crate::schema::orient::{BedSide, MirrorPlane, Orient};
use crate::{EngineError, Result, Session};

/// How a mesh export moves the bodies it writes.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Placing {
    /// `lay_on_print_faces`: each body on its print face, before `orient` turns them all.
    pub lay: bool,
    pub orient: Option<Orient>,
}

impl Placing {
    /// Whether any body may be written elsewhere than it lies.
    pub(super) fn moves(&self) -> bool {
        self.lay || self.orient.is_some()
    }
}

/// `orient` as the mesh exports read it. Only STL and 3MF take it.
pub(super) fn orient(p: &Value, cmd: &str, format: solidcraft_io::Format) -> Result<Option<Orient>> {
    crate::schema::orient::read(p.get("orient"), format.takes("orient")).map_err(|e| bad(cmd, e))
}

/// The map `orient` asks for: mirrored, then its side turned down to the bed, then turned by the
/// angles, all about the origin. `None` when it moves nothing.
fn map(orient: &Orient) -> Option<affine::Matrix> {
    let mirrored = match orient.mirror {
        None => affine::IDENTITY,
        Some(plane) => {
            let square = match plane {
                MirrorPlane::Yz => [-1., 1., 1.],
                MirrorPlane::Xz => [1., -1., 1.],
                MirrorPlane::Xy => [1., 1., -1.],
            };
            affine::scaling([0.; 3], square, None)
        }
    };
    let down = match orient.down.unwrap_or(BedSide::Bottom) {
        BedSide::Bottom => [0., 0., 0.],
        BedSide::Top => [180., 0., 0.],
        BedSide::Front => [90., 0., 0.],
        BedSide::Back => [-90., 0., 0.],
        BedSide::Left => [0., -90., 0.],
        BedSide::Right => [0., 90., 0.],
    };
    let down = affine::turned_about_axes(down)?;
    let turned = affine::turned_about_axes(orient.rotate.unwrap_or_default())?;
    let map = affine::concat(&affine::concat(&mirrored, &down), &turned);
    (map != affine::IDENTITY).then_some(map)
}

/// Move the bodies of `state` named in `bodies` (all of them when it is empty) as `orient` says.
/// Nothing is written with some of them moved: the first that can't be ends the export.
fn turn(state: &mut ModelState, bodies: &[String], orient: &Orient) -> Result<()> {
    let Some(map) = map(orient) else { return Ok(()) };
    for b in state.bodies.iter_mut().filter(|b| bodies.is_empty() || bodies.contains(&b.name)) {
        b.body = solidcraft_kernel::transform_matrix(&b.body, map)
            .map_err(|e| EngineError::Other(format!("`{}` can't be turned or mirrored for the file: {e}", b.name)))?;
    }
    Ok(())
}

/// Move the bodies being written as `placing` says; which were laid on their print faces.
pub(super) fn place(s: &Session, state: &mut ModelState, bodies: &[String], parts: &[(String, Vec<String>)], placing: &Placing) -> Result<Laid> {
    let laid = if placing.lay { print_face::lay_on_print_faces(s, state, bodies, parts) } else { Laid::default() };
    if let Some(orient) = &placing.orient {
        turn(state, bodies, orient)?;
    }
    Ok(laid)
}

impl Session {
    /// The bodies an export with these `bodies` and `orient` writes, where it writes them: what
    /// Save As Mesh shows while its window is open.
    pub fn oriented_bodies(&self, p: &Value) -> Result<Vec<ModelBody>> {
        let cmd = "file.save_mesh";
        let names = crate::params::string_list(cmd, p, "bodies")?;
        let orient = orient(p, cmd, solidcraft_io::Format::STL_BINARY)?;
        let mut state = ModelState::clone(&*self.world_state()?);
        state.bodies.retain(|b| names.is_empty() || names.contains(&b.name));
        if let Some(orient) = &orient {
            turn(&mut state, &[], orient)?;
        }
        // Made anew: a body the view has drawn keeps the triangles it was drawn with, which lie
        // where the design has it.
        Ok(state.bodies.into_iter().map(|b| ModelBody::new(b.name, b.body, b.feature)).collect())
    }
}

#[cfg(test)]
#[path = "orient_tests.rs"]
mod tests;
