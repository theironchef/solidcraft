//! Jog on a sheet made from surfaces (#6046, #6748): an offset step across a flat panel, made as
//! two folds. The first bends the panel along the jog line; the second bends the panel the first
//! made back the other way, a straight wall further on, so the far side ends up parallel to where
//! it was and `offset` from it. Both bends take their zones from the panels' own material, so the
//! flat keeps its size. With `keep_length` the sheet is given what the step uses up instead (#27478):
//! the far side stays where it was along the panel, and the flat grows.

use cad_geom::det::DetMath;
use solidcraft_feature_sheet_metal::JointKind;
use solidcraft_geom::prelude::*;
use solidcraft_kernel::BoolOp;
use solidcraft_kernel::api::{Loop2, Region2, Vec2, Vec3};

use crate::sheet_surface::{ON_LINE, RegionOrigins, compose_regions, entry};
use crate::{DocError, FoldSide, Result, SurfaceSheet};

fn err<T>(msg: impl Into<String>) -> Result<T> {
    Err(DocError::Invalid(msg.into()))
}

/// The step a jog makes: its `offset`, what it is measured between (`measure`: `outside`, outer
/// face to outer face; `inside`, inner face to inner face; `faces`, a face to the same face), the
/// `angle` and inside `radius` of both bends, where the jog line sits in the whole jog
/// (`position`: `start`, `middle` or `end` of the two bends and the wall, from the line toward
/// the side that moves), `flip`, stepping toward the material rather than away from it, and
/// `keep_length`, the side that moves kept where it was along the panel.
#[derive(Clone, Copy, Debug)]
pub(crate) struct JogStep<'a> {
    pub offset: f64,
    pub measure: &'a str,
    pub angle: f64,
    pub radius: f64,
    pub position: &'a str,
    pub flip: bool,
    pub keep_length: bool,
}

impl JogStep<'_> {
    /// The face-to-same-face shift `H` the offset asks for, and how the offset was measured.
    fn shift(&self, t: f64) -> Result<(f64, f64, &'static str)> {
        let (to_faces, name) = match self.measure {
            "outside" => (-t, "outside to outside"),
            "inside" => (t, "inside to inside"),
            "faces" => (0.0, "face to the same face"),
            o => return err(format!("unknown jog measure `{o}` (outside, inside or faces)")),
        };
        Ok((self.offset + to_faces, to_faces, name))
    }

    /// The flat sheet the jog takes, in a sheet `t` thick of K-factor `k`.
    fn span(&self, t: f64, k: f64) -> Result<JogSpan> {
        let JogStep { offset, angle, radius, position, .. } = *self;
        if !(angle > 1e-6 && angle <= std::f64::consts::PI - 1e-6) {
            return err("the fold angle must be between 0 and 180°");
        }
        if !(radius >= 0.0) {
            return err("the bend radius must not be negative");
        }
        if !offset.is_finite() || offset < 0.0 {
            return err("the jog offset must be a number that is not negative");
        }
        let (h, to_faces, name) = self.shift(t)?;
        let min_h = min_shift(angle, radius, t);
        let wall = (h - min_h) / angle.det_sin();
        if !(wall > 1e-3) {
            return err(format!(
                "the offset is too small for two bends of radius {radius:.3} mm at {:.1}°: measured {name} it must be more than {:.3} mm (it is {offset:.3} mm)",
                angle.to_degrees(),
                min_h - to_faces
            ));
        }
        let bend = angle * (radius + k * t);
        let whole = 2.0 * bend + wall;
        let back = match position {
            "start" => 0.0,
            "middle" | "center" | "centre" => whole / 2.0,
            "end" => whole,
            o => return err(format!("unknown jog position `{o}` (start, middle or end)")),
        };
        // Along the panel each of the two bends reaches its radius times sin θ, one measured on its
        // inside and one on its outside, and the wall its length times cos θ.
        let along = (2.0 * radius + t) * angle.det_sin() + wall * angle.det_cos();
        Ok(JogSpan { bend, wall, back, ahead: whole - back, added: if self.keep_length { whole - along } else { 0.0 } })
    }
}

/// The flat sheet a jog takes across its line: each bend's width and the straight wall's between
/// them, and how much of the whole lies `back` from the line, on the side that stays, and
/// `ahead` of it, on the side that moves. `added` is the flat length the jog brings with it,
/// between its first bend and its wall, so that the panel is as long as it was: 0 without
/// `keep_length`, and a little under 0 where the bends are longer along the panel than in the flat.
#[derive(Clone, Copy, Debug)]
struct JogSpan {
    bend: f64,
    wall: f64,
    back: f64,
    ahead: f64,
    added: f64,
}

impl JogSpan {
    /// Refuses a jog the flat sheet from its line, `stays` on the side that stays and `moves` on
    /// the side that moves, has no room for: some of the sheet is left past it on both sides.
    fn fits(&self, [stays, moves]: [f64; 2]) -> Result<()> {
        let short = |takes: f64, there: f64, side: &str| {
            err(format!(
                "the jog doesn't fit: it takes {takes:.3} mm of flat sheet on the side of its line that {side}, and there is {there:.3} mm. Move the line, or use a smaller offset or radius"
            ))
        };
        let ahead = self.ahead - self.added;
        if moves <= ahead + 1e-6 {
            return short(ahead, moves, "moves");
        }
        if self.back > 0.0 && stays <= self.back + 1e-6 {
            return short(self.back, stays, "stays");
        }
        Ok(())
    }
}

/// The smallest face-to-same-face shift of a jog with bends of `angle` and inside `radius` in a
/// sheet `t` thick: the one whose straight wall has no length.
fn min_shift(angle: f64, radius: f64, t: f64) -> f64 {
    (2.0 * radius + t) * (1.0 - angle.det_cos())
}

impl SurfaceSheet {
    /// Which side of a jog's line from `a` to `b` stays put, decided once, when the jog is made,
    /// as a fold decides it ([`Self::fold_side`]): the side `fixed` lies on, else the side with
    /// more of the sheet joined to it. Where neither can, for want of room, says how much the jog
    /// takes.
    pub(crate) fn jog_side(&self, a: Vec3, b: Vec3, step: JogStep<'_>, fixed: Option<Vec3>) -> Result<FoldSide> {
        let JogStep { angle, radius, position, flip, .. } = step;
        let side = |bend_at: &str| self.fold_side(a, b, angle, radius, bend_at, flip, fixed, false);
        // A bend past the line needs sheet there that a jog ending at its line doesn't.
        let found = side("start").or_else(|e| if position == "end" { side("end") } else { Err(e) });
        if found.is_err() {
            let span = step.span(self.sheet.thickness, self.sheet.k_factor)?;
            span.fits(self.fold_toward((a, b), angle, radius, flip, Err(fixed))?.2)?;
        }
        found
    }

    /// A jog along the line from `a` to `b` (the body's coordinates) on a face of one of the
    /// sheet's flat panels: the side `stays` (left or right of the line as drawn, see
    /// [`FoldSide`]) stays put, and the other bends by the step's angle, runs straight for a wall
    /// `L = (H − (2R + T)(1 − cos θ)) / sin θ` and bends back, so it lies `H` from where it was,
    /// face to the same face. Two folds of [`Self::add_fold`]; `made` is called after each, with
    /// the sheet as it was before that fold and the fold's line, so each fold's new panels are
    /// keyed as a fold's are. Returns the second bend's joint; an error leaves the sheet as it was.
    /// With the step's `keep_length` the sheet is lengthened between the first bend and the wall
    /// ([`Self::lengthen_past_bend`]), so the side that moves goes `H` across and nowhere along.
    pub(crate) fn add_jog(
        &mut self,
        a: Vec3,
        b: Vec3,
        step: JogStep<'_>,
        stays: FoldSide,
        made: &mut dyn FnMut(&mut SurfaceSheet, &SurfaceSheet, [Vec3; 2]),
    ) -> Result<usize> {
        let mut work = self.clone();
        let j = work.jog(a, b, step, stays, made)?;
        *self = work;
        Ok(j)
    }

    fn jog(
        &mut self,
        a: Vec3,
        b: Vec3,
        step: JogStep<'_>,
        stays: FoldSide,
        made: &mut dyn FnMut(&mut SurfaceSheet, &SurfaceSheet, [Vec3; 2]),
    ) -> Result<usize> {
        let JogStep { angle, radius, flip, .. } = step;
        let span = step.span(self.sheet.thickness, self.sheet.k_factor)?;
        let JogSpan { bend: ba, wall, back, added, .. } = span;
        // The panel the line lies on, and `n` across the line toward the side that moves, in the
        // panel's chart.
        let (place, n, room) = self.fold_toward((a, b), angle, radius, flip, Ok(stays))?;
        span.fits(room)?;
        let on = |v: Vec2| Vec3::new(v.x, v.y, 0.0);
        let nw = place.vector(on(n));
        // The first bend: its zone starts `back` short of the line, toward the side that stays.
        // The shifted line runs the same way, so the same side of it stays.
        let (a1, b1) = (a - nw * back, b - nw * back);
        let joints = self.sheet.joints.len();
        let before = self.clone();
        let first = self.add_fold(a1, b1, angle, radius, "start", flip, stays)?;
        if self.sheet.joints.len() != joints + 1 {
            return err("not supported yet: a jog whose first bend splits the sheet into separate tabs");
        }
        made(self, &before, [a1, b1]);
        if added != 0.0 {
            self.lengthen_past_bend(first, added)?;
        }
        // The second bends the wall the first made back the other way, `wall` past the first's
        // zone, on the wall's own chart (the panel's, cut), with the wall's side staying.
        let (wall_panel, from, along, length) = match self.sheet.joints.get(first) {
            Some(j) => match &j.kind {
                JointKind::Bend(bend) => (j.b.panel, j.b.origin, j.b.dir, bend.length),
                _ => return err("jog"),
            },
            None => return err("jog"),
        };
        let at = {
            let dev = self.develop().map_err(|e| DocError::Invalid(e.to_string()))?;
            let folded = crate::sheet_surface_convert::fold_onto(&self.sheet, &dev, &self.places)?;
            folded.places.get(wall_panel).copied().flatten().ok_or_else(|| DocError::Invalid("a panel of the jog has no place".into()))?
        };
        // Across the bend into the wall, in the wall's chart: an anchor's `b` panel lies on the
        // right of its line ([`solidcraft_feature_sheet_metal::Anchor`]).
        let into = -along.perp();
        // The first bend may have taken a tab of the panel only, shorter than the panel is.
        if let Some(tab) = self.sheet.panels.get(wall_panel) {
            let past = crate::sheet_surface_features::extent(&tab.region, into).1 - cad_geom::sketch::along(from, into);
            span.fits([room[0], past - added + ba - back])?;
        }
        let start = from + into * wall;
        let (a2, b2) = (at.point(on(start)), at.point(on(start + along * length)));
        // The wall's side stays: a point on it decides, as a fold's fixed point does.
        let keep = at.point(on(from + into * (wall / 2.0)));
        let wall_stays = self.fold_side(a2, b2, angle, radius, "start", !flip, Some(keep), false)?;
        let joints = self.sheet.joints.len();
        let before = self.clone();
        let second = self.add_fold(a2, b2, angle, radius, "start", !flip, wall_stays)?;
        if self.sheet.joints.len() != joints + 1 {
            return err("not supported yet: a jog whose second bend splits the sheet into separate tabs");
        }
        made(self, &before, [a2, b2]);
        Ok(second)
    }

    /// Adds `by` of flat sheet (takes it away where `by` is negative) between bend `joint` and the
    /// panel on its `b` side, across the whole of the edge the panel has on the bend. The panel's
    /// chart stays as it is, with every hole and joint on it, and its line on the bend moves back
    /// by `by`: so the whole panel, and what hangs on it, lies `by` further from the bend.
    fn lengthen_past_bend(&mut self, joint: usize, by: f64) -> Result<()> {
        let j = entry(&self.sheet.joints, joint, "joint")?;
        let (near, panel, origin, u) = (j.a.panel, j.b.panel, j.b.origin, j.b.dir);
        // Away from the bend, in the panel's chart: its material lies on the right of its line.
        let into = -u.perp();
        let level = cad_geom::sketch::along(origin, into);
        // A hole across the bend's far line is cut from the flat as one piece: moved apart there it
        // would be no hole that was drawn.
        for cut in self.sheet.cuts.iter().filter(|c| c.panel == near || c.panel == panel) {
            let (lo, hi) = crate::sheet_surface_features::extent(&cut.region, into);
            if lo < level - ON_LINE && hi > level + ON_LINE {
                return err(
                    "not supported yet: a jog that keeps the length, with a hole across the end of its first bend. Move the line or the hole",
                );
            }
        }
        let region = entry(&self.sheet.panels, panel, "panel")?.region.clone();
        let source = self.panel_origins(panel);
        let strip = |from: f64, to: f64, (lo, hi): (f64, f64)| Region2 {
            outer: Loop2::polygon(&[into * from + u * lo, into * from + u * hi, into * to + u * hi, into * to + u * lo]).ccw(),
            holes: Vec::new(),
        };
        let (strips, op): (Vec<Region2>, BoolOp) = if by > 0.0 {
            let edges = std::iter::once(&region.outer)
                .chain(&region.holes)
                .flat_map(|l| crate::sheet_surface_features::edges_on(&Region2 { outer: l.clone(), holes: Vec::new() }, (into, u), level, ON_LINE));
            (edges.map(|e| strip(level - by, level, e)).collect(), BoolOp::Union)
        } else {
            let (lo, hi) = crate::sheet_surface_features::extent(&region, u);
            (vec![strip(level - 1.0, level - by, (lo - 1.0, hi + 1.0))], BoolOp::Cut)
        };
        if strips.is_empty() {
            return err("a jog that keeps the length found no edge of the sheet along its first bend");
        }
        let unknown: Vec<RegionOrigins> = strips.iter().map(RegionOrigins::unknown).collect();
        let made = compose_regions(
            solidcraft_kernel::planar_regions_boolean_with_history(std::slice::from_ref(&region), &strips, op, 1e-9)?,
            &[source],
            &unknown,
            &mut crate::sheet::FlatWork::new(),
        );
        let ([grown], [origins]) = (made.geometry.as_slice(), made.origins.as_slice()) else {
            return err("not supported yet: a jog that keeps the length and whose first bend parts the sheet");
        };
        if let Some(p) = self.sheet.panels.get_mut(panel) {
            p.region = grown.clone();
        }
        self.remember_panel_origins(panel, origins.clone());
        if let Some(j) = self.sheet.joints.get_mut(joint) {
            j.b.origin = origin - into * by;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_smallest_shift_leaves_no_wall() {
        // At 90° the two bends alone step 2R + T; at 45° (2R + T)(1 − cos 45°).
        assert!((min_shift(std::f64::consts::FRAC_PI_2, 2.0, 2.0) - 6.0).abs() < 1e-12);
        let at45 = min_shift(std::f64::consts::FRAC_PI_4, 2.0, 2.0);
        assert!((at45 - 6.0 * (1.0 - 0.5_f64.sqrt())).abs() < 1e-12);
    }

    #[test]
    fn each_measure_is_the_shift_by_a_thickness() {
        let step = |measure| JogStep { offset: 20.0, measure, angle: 1.0, radius: 2.0, position: "start", flip: false, keep_length: false };
        assert_eq!(step("outside").shift(2.0).ok().map(|s| s.0), Some(18.0));
        assert_eq!(step("inside").shift(2.0).ok().map(|s| s.0), Some(22.0));
        assert_eq!(step("faces").shift(2.0).ok().map(|s| s.0), Some(20.0));
        assert!(step("sideways").shift(2.0).is_err());
    }

    #[test]
    fn a_kept_length_adds_what_the_step_uses_up() {
        // The plate of #27478: 0.75 thick, k 0.5, R1, 2.5 at 45°, which came out 0.917 shorter.
        let step =
            |keep_length, angle: f64| JogStep { offset: 2.5, measure: "faces", angle, radius: 1.0, position: "middle", flip: false, keep_length };
        let quarter = std::f64::consts::FRAC_PI_4;
        let added = step(true, quarter).span(0.75, 0.5).map(|s| s.added).unwrap();
        assert!((added - 0.917).abs() < 5e-4, "{added}");
        assert_eq!(step(false, quarter).span(0.75, 0.5).map(|s| s.added).ok(), Some(0.0));
        // At 90° along the panel the step is 2R + T long, and its flat two bends and the wall.
        let square = step(true, 2.0 * quarter).span(0.75, 0.5).unwrap();
        assert!((square.added - (2.0 * square.bend + square.wall - 2.75)).abs() < 1e-12);
    }
}
