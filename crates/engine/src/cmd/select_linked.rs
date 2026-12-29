//! Select Linked (`select.linked`, #18099): everything connected to the selected faces and edges
//! of a body, over shared edges and corners, or only as far as a limit on the angle allows.
//!
//! What touches what is the body's exact topology. The angle between two faces is the continuity
//! analysis's, on their exact surfaces along the edge they share; the one between two edges is
//! read from their exact curves at the corner. Never the mesh.

use std::collections::{BTreeMap, BTreeSet};

use cad_geom::vector::{EFF_ZERO_SQ, angle_between, scaled};
use serde_json::Value;
use solidcraft_doc::ModelBody;
use solidcraft_kernel::query::Query;

use super::CommandSpec;
use crate::params::bad;
use crate::schema::select::{LinkedParams, LinkedResult, UnclassifiedEdge};
use crate::schema::{TypedContract, output_schema_for};
use crate::{Result, Sel, Session};

const CMD: &str = "select.linked";

const CONTRACT: TypedContract<LinkedParams> = TypedContract::new();

/// An angle this little over the limit (degrees) is still within it: a box's own 90° corner is
/// read back with rounding in its last digits.
const ROUNDING_DEG: f64 = 1e-6;

/// Edges measured in one go: the kernel reads a limited number of points for each request.
const EDGES_AT_ONCE: usize = 4096;

pub static COMMANDS: &[CommandSpec] = &[CommandSpec::new(CMD, "Select Linked", crate::checked!("select.linked", select_linked))
    .icon("select")
    .noundo()
    .contract(&CONTRACT)
    .output(output_schema_for::<LinkedResult>)
    .params(
        "angle_deg?: 0…180 (no limit when absent) → adds every face connected to a selected face over shared edges, and every edge connected to a selected edge at corners, within its body. \
         With angle_deg, faces only over edges where their normals turn by no more than that all along (exact surfaces; 0 for faces that run on smoothly, 90 at a box's edge), \
         and edges only where they turn by no more than that at the corner (exact curves). Other items stay selected. `undecided` lists the edges whose angle could not be read; it stops there",
    )];

/// What one step may go over: the items it joins, and an edge to name when its angle is unknown.
struct Links {
    /// Pairs of neighbours.
    pairs: Vec<[usize; 2]>,
    unknown: Vec<Unknown>,
}

/// Neighbours whose angle could not be read, with the edges to name.
type Unknown = ([usize; 2], Vec<usize>);

fn select_linked(s: &mut Session, p: &Value) -> Result<Value> {
    let request: LinkedParams = crate::schema::read(CMD, p)?;
    if request.angle_deg.is_some_and(|a| !(0.0..=180.0).contains(&a)) {
        return Err(bad(CMD, "`angle_deg` must be 0…180 degrees"));
    }
    let limit = request.angle_deg.map(|a| a + ROUNDING_DEG);
    let state = s.world_state()?;
    let mut picked: BTreeMap<(&str, bool), BTreeSet<usize>> = BTreeMap::new();
    for sel in &s.selection {
        match sel {
            Sel::Face { body, index, .. } => picked.entry((body.as_str(), true)).or_default().insert(*index),
            Sel::Edge { body, index, .. } => picked.entry((body.as_str(), false)).or_default().insert(*index),
            _ => continue,
        };
    }
    let mut any = false;
    let mut new: Vec<Sel> = Vec::new();
    let mut undecided: BTreeSet<(String, usize)> = BTreeSet::new();
    for ((name, faces), start) in picked {
        let Some(body) = state.body(name) else { continue };
        // A mesh body has no exact faces to go over.
        if body.body.topology().face_count() == 0 {
            continue;
        }
        any = true;
        let (reached, unknown) = match limit.filter(|_| faces) {
            Some(limit) => smooth_faces(body, limit, &start)?,
            None => {
                let links = if faces { face_links(body) } else { edge_links(body, limit) };
                (reach(&links.pairs, &start), links.unknown)
            }
        };
        for (_, edges) in unknown.iter().filter(|([a, b], _)| reached.contains(a) != reached.contains(b)) {
            undecided.extend(edges.iter().map(|e| (name.to_string(), *e)));
        }
        let wanted: Vec<usize> = reached.difference(&start).copied().collect();
        if s.selection.len() + new.len() + wanted.len() > super::edit::MAX_SELECTION {
            return Err(bad(CMD, "too many items"));
        }
        new.extend(super::edit::picks_of(body, faces, &wanted));
    }
    if !any {
        return Err(bad(CMD, "select faces or edges of a solid or surface body"));
    }
    drop(state);
    s.selection.extend(new);
    s.selection_all_bodies = false;
    s.refresh_display();
    let result = LinkedResult {
        selected: s.selection.len(),
        undecided: undecided.into_iter().map(|(body, edge)| UnclassifiedEdge { body, edge }).collect(),
        param_warnings: Vec::new(),
    };
    serde_json::to_value(result).map_err(|e| bad(CMD, e.to_string()))
}

/// Everything the pairs lead to from `start`, `start` with it.
fn reach(pairs: &[[usize; 2]], start: &BTreeSet<usize>) -> BTreeSet<usize> {
    let mut beside: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for [a, b] in pairs {
        beside.entry(*a).or_default().push(*b);
        beside.entry(*b).or_default().push(*a);
    }
    let mut reached = start.clone();
    let mut left: Vec<usize> = start.iter().copied().collect();
    while let Some(at) = left.pop() {
        for next in beside.get(&at).into_iter().flatten() {
            if reached.insert(*next) {
                left.push(*next);
            }
        }
    }
    reached
}

/// The faces that share an edge.
fn face_links(body: &ModelBody) -> Links {
    let topology = body.body.topology();
    let mut pairs = Vec::new();
    for edge in 0..topology.edge_count() {
        if let [first, rest @ ..] = topology.edge_faces(edge).as_slice() {
            pairs.extend(rest.iter().map(|f| [*first, *f]));
        }
    }
    Links { pairs, unknown: Vec::new() }
}

/// Every face `start` leads to over edges where the two faces' normals turn by no more than
/// `limit` all along, `start` with it, and the neighbours whose angle could not be read. Only the
/// edges round the faces reached so far are measured, however many the body has.
fn smooth_faces(body: &ModelBody, limit: f64, start: &BTreeSet<usize>) -> Result<(BTreeSet<usize>, Vec<Unknown>)> {
    let topology = body.body.topology();
    let mut beside: BTreeMap<usize, Vec<(usize, usize)>> = BTreeMap::new();
    let mut unknown: Vec<Unknown> = Vec::new();
    for edge in 0..topology.edge_count() {
        match topology.edge_faces(edge).as_slice() {
            [a, b] => {
                beside.entry(*a).or_default().push((edge, *b));
                beside.entry(*b).or_default().push((edge, *a));
            }
            // Three or more faces along one edge have no one angle; the first stands for them all.
            [first, rest @ ..] => unknown.extend(rest.iter().map(|f| ([*first, *f], vec![edge]))),
            [] => {}
        }
    }
    let mut reached = start.clone();
    let mut measured: BTreeSet<usize> = BTreeSet::new();
    let mut from: Vec<usize> = start.iter().copied().collect();
    while !from.is_empty() {
        let mut ahead: BTreeMap<usize, [usize; 2]> = BTreeMap::new();
        for face in std::mem::take(&mut from) {
            for (edge, other) in beside.get(&face).into_iter().flatten() {
                if !reached.contains(other) && measured.insert(*edge) {
                    ahead.insert(*edge, [face, *other]);
                }
            }
        }
        let edges: Vec<usize> = ahead.keys().copied().collect();
        for some in edges.chunks(EDGES_AT_ONCE) {
            let report = crate::kernel::edge_seams(&body.body, some, crate::kernel::DEFAULT_SAMPLES)?;
            let angles: BTreeMap<usize, f64> =
                report.seams.iter().filter(|seam| read_all_along(seam)).map(|seam| (seam.edge, seam.normal_angle_deg.value)).collect();
            for edge in some {
                let Some(&[face, other]) = ahead.get(edge) else { continue };
                match angles.get(edge) {
                    Some(angle) if *angle <= limit => {
                        if reached.insert(other) {
                            from.push(other);
                        }
                    }
                    Some(angle) if angle.is_finite() => {}
                    _ => unknown.push(([face, other], vec![*edge])),
                }
            }
        }
    }
    Ok((reached, unknown))
}

/// Whether the angle was read at every point between the edge's ends. An end itself may be the
/// tip of a cone, where a face has no normal: the points beside it speak for it.
fn read_all_along(seam: &crate::kernel::SeamReport) -> bool {
    let between = seam.stations.iter().filter(|s| s.edge_fraction > 0.0 && s.edge_fraction < 1.0).count();
    between + 2 == crate::kernel::DEFAULT_SAMPLES
}

/// The edges that meet at a corner. With a limit, only those that turn by no more than it there.
/// A seam, the line where a round face closes on itself, is no edge anyone sees and is left out.
fn edge_links(body: &ModelBody, limit: Option<f64>) -> Links {
    let topology = body.body.topology();
    let mut links = Links { pairs: Vec::new(), unknown: Vec::new() };
    // Each corner's edges, with whether the corner is the edge's end.
    let mut corners: BTreeMap<u32, Vec<(usize, bool)>> = BTreeMap::new();
    for edge in 0..topology.edge_count() {
        if topology.edge_face_pair(edge).is_some_and(|[a, b]| a == b) {
            continue;
        }
        if let Some([start, end]) = topology.edge_vertices(edge) {
            corners.entry(start).or_default().push((edge, false));
            corners.entry(end).or_default().push((edge, true));
        }
    }
    let query = Query::of(&body.body);
    for edges in corners.values() {
        // The way each edge leaves the corner; only a limit needs it.
        let ways: Vec<(usize, Option<[f64; 3]>)> =
            edges.iter().map(|(edge, at_end)| (*edge, limit.and_then(|_| leaves(&query, *edge, *at_end)))).collect();
        for (i, (a, from)) in ways.iter().enumerate() {
            for (b, to) in ways.iter().skip(i + 1).filter(|(b, _)| b != a) {
                let Some(limit) = limit else {
                    links.pairs.push([*a, *b]);
                    continue;
                };
                // Coming along one edge, how far to turn to go on along the other.
                let turn = from.zip(*to).and_then(|(from, to)| angle_between(scaled(from, -1.0), to, EFF_ZERO_SQ));
                match turn.map(f64::to_degrees) {
                    Some(turn) if turn <= limit => links.pairs.push([*a, *b]),
                    Some(turn) if turn.is_finite() => {}
                    _ => links.unknown.push(([*a, *b], vec![*a, *b])),
                }
            }
        }
    }
    links
}

/// The direction edge `edge` leaves its start, or its end, along its exact curve.
fn leaves(query: &Query<'_>, edge: usize, at_end: bool) -> Option<[f64; 3]> {
    let [t0, t1] = query.edge_interval(edge)?;
    let (_, along) = query.edge_at(edge, if at_end { t1 } else { t0 })?;
    let along: [f64; 3] = along.into();
    Some(if at_end { scaled(along, -1.0) } else { along })
}
