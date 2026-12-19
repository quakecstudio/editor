// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997  Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from ericwa/ericw-tools@36eec1da2a194467e6baac2f444c2dd04b57d266: light/light.cc, ExportObjFace, ExportObj, Face_NearestCentroid, FindDebugFace, Vertex_NearestPoint, FindDebugVert
// Ported from ericwa/ericw-tools@36eec1da2a194467e6baac2f444c2dd04b57d266: light/ltface.cc, PrintFaceInfo, CalcPoints_Debug
// Ported from ericwa/ericw-tools@36eec1da2a194467e6baac2f444c2dd04b57d266: include/common/qvec.hh, mangle_from_vec

//! What the debug options write (LIGHT-22): the face and vertex `-debugface` and
//! `-debugvert` name, the sample points of that face, and the world as an `.obj`; and the
//! numbers in them as `{fmt}` writes them.

use core::fmt::{self, Write as _};

use crate::extended::math::polygon_centroid;
use crate::extended::phong::Smoothing;
use crate::extended::points::Patch;
use crate::extended::scene::Map;
use crate::face::FaceId;
use crate::{Vec3, to_f32};

/// Below this a number `{fmt}` writes with `{}` takes an exponent.
const SMALLEST_PLAIN: f32 = 1e-4;
/// From this a number `{fmt}` writes with `{}` takes an exponent.
const LARGEST_PLAIN: f32 = 1e16;
/// The least digits of an exponent.
const EXPONENT_DIGITS: usize = 2;
/// The least exponent `%g` writes without one.
const LEAST_FIXED_EXPONENT: i32 = -4;
/// `{:3}` and `{:3.3}` in `PrintFaceInfo`.
const FACE_INFO_WIDTH: usize = 3;
/// `{:.9}` in `ExportObjFace`.
const OBJ_PRECISION: usize = 9;
/// The indent of `PrintFaceInfo`'s vertex lines after the first.
const VERTS_INDENT: &str = "          ";

/// `value` as `{fmt}`'s `{}` writes a `float`: the shortest digits that read back, with an
/// exponent of at least two digits below 1e-4 or from 1e16; `nan` and `inf` by name.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Shortest(pub(crate) f32);

impl fmt::Display for Shortest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let value = self.0;
        let sign = if value.is_sign_negative() { "-" } else { "" };
        if value.is_nan() {
            return write!(f, "{sign}nan");
        }
        if value.is_infinite() {
            return write!(f, "{sign}inf");
        }
        let magnitude = value.abs();
        if magnitude != 0.0 && !(SMALLEST_PLAIN..LARGEST_PLAIN).contains(&magnitude) {
            let text = format!("{value:e}");
            return f.write_str(&Self::exponent(&text));
        }
        write!(f, "{value}")
    }
}

impl Shortest {
    /// Rust's `1e-5` as C writes it, `1e-05`: a sign and at least two digits.
    fn exponent(text: &str) -> String {
        let Some((mantissa, exponent)) = text.split_once('e') else {
            return text.to_owned();
        };
        let (sign, digits) = match exponent.strip_prefix('-') {
            Some(digits) => ('-', digits),
            None => ('+', exponent),
        };
        format!("{mantissa}e{sign}{digits:0>EXPONENT_DIGITS$}")
    }

    /// A vector as `{fmt}` writes a `qvec`: each number, a space between.
    pub(crate) fn vector(vector: Vec3) -> String {
        let [x, y, z] = vector.get().map(Self);
        format!("{x} {y} {z}")
    }
}

/// `value` as `{fmt}`'s `{:width.precision}` writes a number, which is C's `%g`: `precision`
/// significant digits, in fixed notation for an exponent from -4 to under `precision`, else
/// with one; trailing zeros taken off; right-aligned in `width`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct General {
    pub(crate) value: f64,
    pub(crate) width: usize,
    pub(crate) precision: usize,
}

impl fmt::Display for General {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let width = self.width;
        let text = self.text();
        write!(f, "{text:>width$}")
    }
}

impl General {
    /// The digits, unpadded.
    fn text(self) -> String {
        let value = self.value;
        let sign = if value.is_sign_negative() { "-" } else { "" };
        if value.is_nan() {
            return format!("{sign}nan");
        }
        if value.is_infinite() {
            return format!("{sign}inf");
        }
        let digits = self.precision.max(1);
        let after = digits.saturating_sub(1);
        let scientific = format!("{value:.after$e}");
        let exponent = scientific
            .split_once('e')
            .and_then(|(_, e)| e.parse::<i32>().ok())
            .unwrap_or(0);
        let fixed_below = i32::try_from(digits).unwrap_or(i32::MAX);
        if exponent < LEAST_FIXED_EXPONENT || exponent >= fixed_below {
            let (mantissa, _) = scientific.split_once('e').unwrap_or((&scientific, ""));
            let trimmed = Self::trimmed(mantissa);
            return Shortest::exponent(&format!("{trimmed}e{exponent}"));
        }
        let places =
            usize::try_from(fixed_below.saturating_sub(1).saturating_sub(exponent)).unwrap_or(0);
        Self::trimmed(&format!("{value:.places$}")).to_owned()
    }

    /// `%g`'s trailing zeros taken off a fraction, and a point left with none after it.
    fn trimmed(text: &str) -> &str {
        if text.contains('.') {
            text.trim_end_matches('0').trim_end_matches('.')
        } else {
            text
        }
    }
}

/// `180.0 / Q_PI`, as `mangle_from_vec` scales its radians.
const DEGREES_PER_RADIAN: f64 = 180.0 / core::f64::consts::PI;

/// `qv::mangle_from_vec`: the yaw, pitch and roll, in degrees, that point along `v`.
pub(crate) fn mangle_of(v: Vec3) -> Vec3 {
    let theta = v.y().atan2(v.x());
    let from_up = v.z().clamp(-1.0, 1.0).acos();
    let pitch = to_f32(-(f64::from(from_up) - core::f64::consts::FRAC_PI_2));
    let degrees = to_f32(DEGREES_PER_RADIAN);
    Vec3::new(theta * degrees, pitch * degrees, 0.0)
}

impl Patch {
    /// `CalcPoints_Debug`: each sample, row by row, as a light at its point turned along its
    /// normal, with the face it was put on (-1 for none), whether it is hidden and its place
    /// (LIGHT-22.3).
    pub(crate) fn calcpoints(&self) -> String {
        let mut out = String::new();
        for t in 0..self.height {
            for s in 0..self.width {
                let Some(sample) = self
                    .samples
                    .get(t.saturating_mul(self.width).saturating_add(s))
                else {
                    continue;
                };
                let face = sample
                    .real_face
                    .and_then(|face| i64::try_from(face.index()).ok())
                    .unwrap_or(-1);
                _ = write!(
                    out,
                    "{{\n\"classname\" \"light\"\n\"origin\" \"{}\"\n\"mangle\" \"{}\"\n\
                     \"face\" \"{face}\"\n\"occluded\" \"{}\"\n\"s\" \"{s}\"\n\"t\" \"{t}\"\n}}\n",
                    Shortest::vector(sample.point),
                    Shortest::vector(mangle_of(sample.normal)),
                    sample.occluded,
                );
            }
        }
        out
    }
}

impl Map<'_> {
    /// `Face_NearestCentroid`: the first face whose corners' centroid is nearest `point`;
    /// none when no face's is a number (LIGHT-22.2).
    pub(crate) fn nearest_centroid(&self, point: Vec3) -> Option<FaceId> {
        let mut nearest: Option<(usize, f32)> = None;
        for (index, face) in self.bsp.faces.iter().enumerate() {
            let dist = (polygon_centroid(&self.points(face)) - point).length();
            if dist < nearest.map_or(f32::MAX, |(_, least)| least) {
                nearest = Some((index, dist));
            }
        }
        nearest.map(|(index, _)| FaceId::new(index))
    }

    /// `Vertex_NearestPoint`: the first vertex nearest `point`, none when there is none
    /// (LIGHT-22.2).
    pub(crate) fn nearest_vertex(&self, point: Vec3) -> Option<usize> {
        let mut nearest: Option<(usize, f32)> = None;
        for (index, &vertex) in self.bsp.vertexes.iter().enumerate() {
            let dist = (Vec3::from(vertex) - point).length();
            if dist < nearest.map_or(f32::INFINITY, |(_, least)| least) {
                nearest = Some((index, dist));
            }
        }
        nearest.map(|(index, _)| index)
    }

    /// `PrintFaceInfo`: the face's number, texture, edges and texture axes, then each
    /// corner's vertex, point, normal and edge (LIGHT-22.3).
    pub(crate) fn face_info(&self, face_id: FaceId, smoothing: &Smoothing) -> String {
        let Some(face) = self.face(face_id) else {
            return String::new();
        };
        let vecs = self
            .bsp
            .texinfo
            .get(face.texinfo)
            .map_or_else(Default::default, |info| info.vecs);
        let row = |row: [f32; 4]| {
            let [a, b, c, d] = row.map(Shortest);
            format!("[ {a} {b} {c} {d} ]")
        };
        let mut out = format!(
            "face {}, texture {}, {} edges; vectors:\n{}\n{}\n",
            face_id.index(),
            String::from_utf8_lossy(self.texture_name(face)),
            face.numedges,
            row(vecs[0]),
            row(vecs[1]),
        );
        let shape = smoothing.shapes.get(face_id.index());
        for corner in 0..face.numedges {
            let vertex = self.vertex_at(face, corner);
            let point = vertex
                .and_then(|vertex| self.bsp.vertexes.get(vertex))
                .copied()
                .unwrap_or_default();
            let normal = shape
                .and_then(|shape| shape.normals.get(corner))
                .copied()
                .unwrap_or_default();
            let edge = face
                .firstedge
                .checked_add(corner)
                .and_then(|at| self.bsp.surfedges.get(at))
                .copied()
                .unwrap_or_default();
            let general = |value: f32| General {
                value: f64::from(value),
                width: FACE_INFO_WIDTH,
                precision: FACE_INFO_WIDTH,
            };
            let [px, py, pz] = point.map(general);
            let [nx, ny, nz] = normal.get().map(general);
            let lead = if corner == 0 {
                "    verts "
            } else {
                VERTS_INDENT
            };
            let vertex = vertex.map_or_else(|| "-1".to_owned(), |v| v.to_string());
            _ = writeln!(
                out,
                "{lead} {vertex:>FACE_INFO_WIDTH$} ({px}, {py}, {pz}) :: normal ({nx}, {ny}, \
                 {nz}) :: edge {edge}"
            );
        }
        out
    }

    /// Whether a face of the world has a corner, whose normal `ExportObjFace` would read.
    pub(crate) fn has_world_corners(&self) -> bool {
        self.bsp.models.first().is_some_and(|world| {
            (world.firstface..world.firstface.saturating_add(world.numfaces)).any(|index| {
                self.face(FaceId::new(index))
                    .is_some_and(|face| face.numedges > 0)
            })
        })
    }

    /// `ExportObj`: each face of the world as an `.obj` polygon, each corner's point and
    /// normal to nine significant digits, the corners reversed, numbered from 1 (LIGHT-22.5).
    pub(crate) fn obj(&self, smoothing: &Smoothing) -> String {
        let mut out = String::new();
        let mut count = 0_usize;
        let (first, faces) = self
            .bsp
            .models
            .first()
            .map_or((0, 0), |world| (world.firstface, world.numfaces));
        let number = |value: f32| General {
            value: f64::from(value),
            width: 0,
            precision: OBJ_PRECISION,
        };
        for index in first..first.saturating_add(faces) {
            let Some(face) = self.face(FaceId::new(index)) else {
                continue;
            };
            let shape = smoothing.shapes.get(index);
            for corner in 0..face.numedges {
                let point = self
                    .vertex_at(face, corner)
                    .and_then(|vertex| self.bsp.vertexes.get(vertex))
                    .copied()
                    .unwrap_or_default();
                let normal = shape
                    .and_then(|shape| shape.normals.get(corner))
                    .copied()
                    .unwrap_or_default();
                let [x, y, z] = point.map(number);
                let [nx, ny, nz] = normal.get().map(number);
                _ = writeln!(out, "v {x} {y} {z}\nvn {nx} {ny} {nz}");
            }
            out.push('f');
            for corner in 0..face.numedges {
                let place = count
                    .saturating_add(face.numedges.saturating_sub(1).saturating_sub(corner))
                    .saturating_add(1);
                _ = write!(out, " {place}//{place}");
            }
            out.push('\n');
            count = count.saturating_add(face.numedges);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec LIGHT-22.6: {} writes the shortest digits that read back, with a two-digit
    // exponent below 1e-4 and from 1e16.
    #[test]
    fn shortest_writes_as_fmt_does() {
        let text = |v: f32| Shortest(v).to_string();
        assert_eq!(text(0.0), "0");
        assert_eq!(text(-0.0), "-0");
        assert_eq!(text(0.707_106_77), "0.70710677");
        assert_eq!(text(1e-5), "1e-05");
        assert_eq!(text(1e20), "1e+20");
        assert_eq!(text(123_456.0), "123456");
        assert_eq!(text(f32::NAN), "nan");
        assert_eq!(text(f32::NEG_INFINITY), "-inf");
        assert_eq!(Shortest::vector(Vec3::new(1.5, -2.0, 0.0)), "1.5 -2 0");
    }

    // spec LIGHT-22.6: {:w.p} is %g: p significant digits, an exponent below -4 or from p,
    // trailing zeros taken off, right-aligned in w.
    #[test]
    fn general_writes_as_percent_g() {
        let text = |value: f64, width, precision| {
            General {
                value,
                width,
                precision,
            }
            .to_string()
        };
        assert_eq!(text(0.0, 3, 3), "  0");
        assert_eq!(text(-1.0, 3, 3), " -1");
        assert_eq!(text(1234.5, 3, 3), "1.23e+03");
        assert_eq!(text(16.25, 3, 3), "16.2");
        assert_eq!(text(123_456.0, 3, 3), "1.23e+05");
        assert_eq!(text(1e-5, 3, 3), "1e-05");
        assert_eq!(text(f64::from(0.707_106_77_f32), 0, 9), "0.707106769");
        assert_eq!(text(f64::from(1e20_f32), 0, 9), "1.00000002e+20");
        assert_eq!(text(f64::from(1e-5_f32), 0, 9), "9.99999975e-06");
        assert_eq!(text(128.0, 0, 9), "128");
    }

    // spec LIGHT-22.3: a normal's mangle is its yaw and its pitch up from level, in degrees.
    #[test]
    fn a_mangle_points_along_the_normal() {
        assert_eq!(
            mangle_of(Vec3::new(0.0, 0.0, 1.0)),
            Vec3::new(0.0, 90.0, 0.0)
        );
        // acosf(0) is the float a little past pi/2, taken from the double pi/2: level is a
        // hair below 0, as ericw-tools writes it.
        assert_eq!(
            mangle_of(Vec3::new(0.0, 1.0, 0.0)),
            Vec3::new(90.0, -2.504_478e-6, 0.0)
        );
        assert_eq!(mangle_of(Vec3::new(-1.0, 0.0, 0.0)).x(), 180.0);
    }
}
