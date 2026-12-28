//! The sketches and construction geometry of a linked design that has no bodies (#16826): a frame
//! or an envelope drawn once, which other designs build on.
//!
//! A link brings the bodies of its design. A design that has none is linked for what it does have:
//! each of its sketches, construction planes, axes and points comes in as a fixed copy in the
//! linked component, where the design shows it, with the ids of its curves and points kept, so a
//! part here can be projected from, dimensioned to or extruded from it. A copy holds no
//! dimensions, constraints or parameters: the design file decides where it lies, and Update Links
//! moves it there ([`DesignLink::references`]), so what is built on it follows.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use solidcraft_doc::construct::{AxisDef, ConstructGeom, GeoRef, PointDef};
use solidcraft_doc::{DesignLink, Document, FeatureKind, MeshData, PlaneRef};
use solidcraft_sketch::{Sketch, WireSpace};

use crate::{EngineError, Result, Session};

/// One sketch, construction plane, axis or point of a linked design, as a link brings it.
#[derive(Clone, Debug)]
pub(super) struct LinkedReference {
    /// Its feature's id in the linked design.
    id: u64,
    name: String,
    /// The fixed copy, in the design's own coordinates: the frame its linked bodies come in.
    kind: FeatureKind,
    /// The design shows it hidden.
    hidden: bool,
}

/// The references of a linked design, shared by the links that read it.
pub(super) type LinkedReferences = Arc<Vec<LinkedReference>>;

/// `sketch` as solved, without what would solve or place it again: its dimensions, constraints and
/// patterns, and its links to geometry the linking design does not have. Its curves and points keep
/// their ids and are fixed.
fn fixed_sketch(sketch: &Sketch) -> Sketch {
    let mut copy = sketch.clone();
    copy.constraints.clear();
    copy.patterns.clear();
    copy.groups.clear();
    copy.links.clear();
    copy.offsets.clear();
    copy.freeform_offsets.clear();
    copy.freeform_chain_offsets.clear();
    copy.wire_constraints.clear();
    copy.equations.clear();
    copy.plane_translation = None;
    for point in &mut copy.points {
        point.link = None;
        point.exprs = None;
        point.fixed = true;
    }
    for curve in &mut copy.curves {
        curve.link = None;
        curve.cut_from = None;
        curve.fixed = true;
    }
    for wire in &mut copy.wires {
        wire.link = None;
        wire.blend = None;
        // The design's own coordinates are the linked component's here, wherever it is placed.
        wire.space = WireSpace::Component;
    }
    copy
}

/// The construction feature that is `geom` and follows nothing.
fn fixed_construction(geom: &ConstructGeom) -> FeatureKind {
    match geom {
        ConstructGeom::Plane(plane) => FeatureKind::ConstructionPlane { plane: PlaneRef::Custom { plane: *plane } },
        ConstructGeom::Axis { origin, dir } => FeatureKind::ConstructionAxis {
            def: AxisDef::TwoPoints { a: GeoRef::Point { p: *origin }, b: GeoRef::Point { p: *origin + *dir } },
            reverse: false,
        },
        ConstructGeom::Point(p) => FeatureKind::ConstructionPoint { def: PointDef::At { point: GeoRef::Point { p: *p } } },
    }
}

/// The sketches and construction geometry `part`, a design to link, has now, in its timeline's
/// order, each where the design shows it: one in a component is taken at that component's first
/// placement, and one in a component the design places nowhere is left out.
pub(super) fn of_design(part: &Session) -> LinkedReferences {
    let state = part.model.state();
    if state.sketches.is_empty() && state.construct.is_empty() {
        return LinkedReferences::default();
    }
    let doc = part.doc.active_assembly();
    let mut frames: BTreeMap<u64, solidcraft_doc::Mat> = BTreeMap::from([(0, solidcraft_doc::IDENTITY)]);
    for (component, path, frame) in doc.placements() {
        if component != 0 && !frames.contains_key(&component) && doc.first_path(component) == path {
            frames.insert(component, frame);
        }
    }
    let mut found = Vec::new();
    for feature in &doc.features {
        let Some(frame) = frames.get(&feature.component) else { continue };
        let (kind, hidden) = if let Some(solved) = state.sketch(feature.id) {
            let mut sketch = solved.sketch.clone();
            for wire in sketch.wires.iter_mut().filter(|w| w.space == WireSpace::Component) {
                solidcraft_doc::map_wire(wire, frame);
            }
            let ConstructGeom::Plane(plane) = ConstructGeom::Plane(solved.plane).placed(frame) else { continue };
            let kind = FeatureKind::Sketch { plane: PlaneRef::Custom { plane }, sketch: fixed_sketch(&sketch) };
            (kind, part.visibility.hidden_sketches.contains(&feature.id))
        } else if let Some(made) = state.construct.iter().find(|c| c.feature == feature.id) {
            (fixed_construction(&made.geom.placed(frame)), part.visibility.hidden_origin.contains(&feature.name))
        } else {
            continue;
        };
        found.push(LinkedReference { id: feature.id, name: feature.name.clone(), kind, hidden });
    }
    Arc::new(found)
}

/// Whether a design read as the Import feature `kind` and the mesh bodies `meshes` has no body. A
/// link whose bodies were left out of the file holds neither records nor STEP text, which is not
/// this.
pub(super) fn holds_no_body(kind: &FeatureKind, meshes: &[MeshData]) -> bool {
    meshes.is_empty() && matches!(kind, FeatureKind::Import { records: Some(records), .. } if records.bodies.is_empty())
}

/// Refuses `kind` and `meshes`, what the design at `shown` gives `link` now, when the design lost every body
/// the link was made for: the link keeps the bodies it has, as it does when the design can't be
/// read. A link of a design without bodies has nothing to lose.
pub(super) fn refuse_lost_bodies(link: &DesignLink, kind: &FeatureKind, meshes: &[MeshData], shown: &str) -> Result<()> {
    if link.references.is_none() && holds_no_body(kind, meshes) { Err(no_bodies(shown)) } else { Ok(()) }
}

/// The refusal of the design at `shown`, which has no body a link could bring.
pub(super) fn no_bodies(shown: &str) -> EngineError {
    EngineError::Other(format!("{shown}: the design has no solid bodies to link"))
}

/// Adds `references` to component `comp`, each under its own name or the first free one after it,
/// and returns what was added, as (its id in the linked design, its id here).
fn add(s: &mut Session, comp: u64, references: &[LinkedReference], but: &HashSet<u64>) -> Result<Vec<(u64, u64)>> {
    let mut brought = Vec::new();
    for reference in references.iter().filter(|r| !but.contains(&r.id)) {
        let taken = |doc: &Document, name: &str| doc.features.iter().any(|f| f.name == name) || doc.name_clash_anywhere(&reference.kind, name);
        let name =
            if taken(&s.doc, &reference.name) { solidcraft_doc::copy_name(&reference.name, |n| taken(&s.doc, n)) } else { reference.name.clone() };
        let here = s.doc_mut().add_feature_in(reference.kind.clone(), Some(&name), comp)?;
        if reference.hidden {
            match reference.kind {
                FeatureKind::Sketch { .. } => s.visibility.hidden_sketches.push(here),
                _ => s.visibility.hidden_origin.push(name),
            }
        }
        brought.push((reference.id, here));
    }
    Ok(brought)
}

/// Makes the copies link `comp` brought those of `references`, its design as read now, and records
/// them ([`DesignLink::references`]): a copy moves to where the design has its original, and what
/// the design gained is added. A copy whose original is gone stays as it was, since parts here may
/// be built on it, and is named in the returned warnings. One deleted here stays deleted. Returns
/// whether the design changed. Nothing to do for a link that brings no references.
pub(super) fn follow(s: &mut Session, comp: u64, references: &[LinkedReference]) -> Result<(bool, Vec<String>)> {
    let Some(brought) = s.doc.links.get(&comp).and_then(|link| link.references.clone()) else {
        return Ok((false, Vec::new()));
    };
    let mut next = Vec::new();
    let (mut changed, mut warnings) = (false, Vec::new());
    for (from, here) in &brought {
        let feature = s.doc.feature(*here).filter(|f| f.component == comp);
        let Some(reference) = references.iter().find(|r| r.id == *from) else {
            if let Some(feature) = feature {
                warnings.push(format!(
                    "the linked design no longer has {}: it stays here as it was, and Update Links leaves it alone from now on",
                    feature.name
                ));
            }
            changed = true;
            continue;
        };
        next.push((*from, *here));
        if feature.is_some_and(|f| f.kind != reference.kind)
            && let Some(f) = s.doc_mut().feature_mut(*here)
        {
            f.kind = reference.kind.clone();
            changed = true;
        }
    }
    let kept: HashSet<u64> = next.iter().map(|(from, _)| *from).collect();
    let fresh = add(s, comp, references, &kept)?;
    changed |= !fresh.is_empty();
    next.extend(fresh);
    if let Some(link) = s.doc_mut().links.get_mut(&comp) {
        link.references = Some(next);
    }
    Ok((changed, warnings))
}

/// The references of a design without bodies brought into its new link `comp`, with what to say
/// when it has none of those either.
pub(super) fn bring(s: &mut Session, comp: u64, name: &str, references: &[LinkedReference]) -> Result<Option<String>> {
    if let Some(link) = s.doc_mut().links.get_mut(&comp) {
        link.references = Some(Vec::new());
    }
    follow(s, comp, references)?;
    Ok(references.is_empty().then(|| {
        format!("{name} has no bodies, sketches or construction geometry yet: its component is empty until that design has some and Update Links brings them")
    }))
}
