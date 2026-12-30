//! `orient`, the key of the STL and 3MF exports that turns and mirrors what they write (#22654).

use schemars::JsonSchema;
use serde::{Deserialize, Deserializer};
use serde_json::Value;

/// How an STL or 3MF export turns and mirrors the bodies it writes, all of them together about
/// the design's origin: first the mirror, then the side for the bed, then the angles. The design
/// itself stays as it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Orient {
    /// Mirror in this plane through the origin, for the other hand of a part. Default: none.
    #[serde(default)]
    pub mirror: Option<MirrorPlane>,
    /// The side of the design that faces down in the file. Default: bottom, as it lies.
    #[serde(default)]
    pub down: Option<BedSide>,
    /// Then turn by these angles in degrees, right-handed about X, then Y, then Z. Default: none.
    #[serde(default)]
    pub rotate: Option<[f64; 3]>,
}

/// The plane an export mirrors in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum MirrorPlane {
    /// The XY plane: Z changes its sign.
    Xy,
    /// The YZ plane: X changes its sign.
    Yz,
    /// The XZ plane: Y changes its sign.
    Xz,
}

/// A side of the design, as the view cube has them with Z up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum BedSide {
    /// The side towards -Z.
    Bottom,
    /// The side towards +Z.
    Top,
    /// The side towards -Y.
    Front,
    /// The side towards +Y.
    Back,
    /// The side towards -X.
    Left,
    /// The side towards +X.
    Right,
}

const ORIENT_MESSAGE: &str =
    "`orient` must hold `mirror` (xy, yz or xz), `down` (bottom, top, front, back, left or right) or `rotate` ([x, y, z] in degrees)";

/// `orient` as the exports read it, or what is wrong with it; `taken` is whether the file's format
/// takes one.
pub(crate) fn read(value: Option<&Value>, taken: bool) -> Result<Option<Orient>, String> {
    let Some(value) = value.filter(|v| !v.is_null()) else { return Ok(None) };
    if !taken {
        return Err("`orient` is for STL and 3MF: other formats keep the design's own axes".into());
    }
    // Only an object: serde would take a list for the struct's fields in order.
    let read = value.is_object().then(|| Orient::deserialize(value).ok()).flatten();
    let finite = |o: &Orient| o.rotate.is_none_or(|angles| angles.iter().all(|a| a.is_finite()));
    read.filter(finite).map(Some).ok_or_else(|| ORIENT_MESSAGE.into())
}

/// The key in a contract, refused with the handler's own message.
pub(super) fn key<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Orient>, D::Error> {
    read(Some(&Value::deserialize(d)?), true).map_err(|e| serde::de::Error::custom(super::check::whole(e)))
}
