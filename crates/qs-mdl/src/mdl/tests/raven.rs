// SPDX-License-Identifier: GPL-3.0-or-later

//! Raven's newer alias models, `RAPO`, as uHexen2's `Mod_LoadAliasModelNew` reads them
//! (H2-10.6 to H2-10.8).

use super::super::fixtures::{MdlSpec, RavenSpec};
use super::super::*;

fn read(spec: &MdlSpec, limits: IdLimits, rules: MdlRules) -> Result<Mdl<'static>, MdlError> {
    let bytes: &'static [u8] = Vec::leak(spec.build());
    Mdl::read_for(bytes, limits, rules)
}

fn hexen2(spec: &MdlSpec) -> Result<Mdl<'static>, MdlError> {
    read(spec, IdLimits::Checked, MdlRules::Hexen2)
}

fn with_raven(raven: RavenSpec) -> MdlSpec {
    MdlSpec {
        raven: Some(raven),
        ..MdlSpec::raven()
    }
}

// spec H2-10.6: Hexen II's loader reads `RAPO` version 50, its header 88 bytes, and Quake's
// refuses it as no `IDPO`; id's format reads under Hexen II's as under Quake's
#[test]
fn hexen2_reads_ravens_format_and_quake_does_not() {
    let spec = MdlSpec::raven();
    let mdl = hexen2(&spec).unwrap();
    assert_eq!(mdl.format, MdlFormat::Raven);
    assert_eq!(mdl.format.header_size(), MDL_H2_HEADER_SIZE);
    assert_eq!(mdl.header.numverts, 3);
    assert_eq!(mdl.frames.len(), 2);
    assert_eq!(
        mdl.end,
        spec.build().len(),
        "the frames follow the triangles"
    );
    assert_eq!(
        read(&spec, IdLimits::Checked, MdlRules::Quake),
        Err(MdlError::WrongId)
    );
    let id = MdlSpec::default();
    let under_hexen2 = hexen2(&id).unwrap();
    assert_eq!(under_hexen2.format, MdlFormat::Id);
    assert_eq!(
        Some(under_hexen2),
        read(&id, IdLimits::Checked, MdlRules::Quake).ok()
    );
    let wrong = MdlSpec {
        version: 6,
        ..MdlSpec::raven()
    };
    let error = hexen2(&wrong).unwrap_err();
    assert_eq!(error, MdlError::WrongRavenVersion { version: 6 });
    assert_eq!(
        error.message("models/ball.mdl"),
        "models/ball.mdl has wrong version number (6 should be 50)"
    );
    let idpo_50 = MdlSpec {
        version: 50,
        ..MdlSpec::default()
    };
    assert_eq!(
        hexen2(&idpo_50),
        Err(MdlError::WrongVersion { version: 50 })
    );
    let short = MdlSpec::raven().build()[..MDL_H2_HEADER_SIZE - 1].to_vec();
    assert_eq!(
        Mdl::read_for(&short, IdLimits::Checked, MdlRules::Hexen2),
        Err(MdlError::Truncated { offset: 0 })
    );
}

// spec H2-10.7: `num_st_verts` texture coordinates are read, not `numverts`; a count below 0
// is refused, and one over 2000 where id's limits are checked
#[test]
fn ravens_texture_coordinates_are_counted_apart() {
    let mdl = hexen2(&MdlSpec::raven()).unwrap();
    assert_eq!(mdl.stverts.len(), 4);
    assert_eq!(
        mdl.stverts[3],
        StVert {
            onseam: 0,
            s: 2,
            t: 0
        }
    );
    let count = |num_st_verts| {
        with_raven(RavenSpec {
            num_st_verts: Some(num_st_verts),
            stindex: vec![[0, 1, 2]],
        })
    };
    assert_eq!(
        hexen2(&count(-1)),
        Err(MdlError::BadStVertCount { count: -1 })
    );
    assert_eq!(
        hexen2(&count(2001)),
        Err(MdlError::BadStVertCount { count: 2001 })
    );
    assert!(
        matches!(
            read(&count(2001), IdLimits::Unchecked, MdlRules::Hexen2),
            Err(MdlError::Truncated { .. })
        ),
        "unchecked, 2001 are read and the file ends first"
    );
    assert_eq!(
        hexen2(&count(-1)).unwrap_err().message("models/ball.mdl"),
        "model models/ball.mdl has -1 texture coordinates, which is invalid"
    );
}

// spec H2-10.8: a triangle's vertices and texture coordinates are each three shorts; the
// skin's s is the coordinate the triangle names; an index past its count is refused, a
// short of 0xffff being -1
#[test]
fn ravens_triangles_name_their_own_coordinates() {
    let mdl = hexen2(&MdlSpec::raven()).unwrap();
    assert_eq!(
        mdl.triangles,
        [Triangle {
            facesfront: 1,
            vertindex: [0, 1, 2],
            stindex: [3, 1, 2],
        }]
    );
    assert_eq!(
        mdl.skin_s(&mdl.triangles[0], 0),
        Some(2),
        "coordinate 3's s"
    );
    let id = hexen2(&MdlSpec::default()).unwrap();
    assert_eq!(id.triangles[0].stindex, id.triangles[0].vertindex);
    let past = with_raven(RavenSpec {
        num_st_verts: None,
        stindex: vec![[3, 4, 2]],
    });
    let error = hexen2(&past).unwrap_err();
    assert_eq!(error, MdlError::BadStIndex { triangle: 0 });
    assert_eq!(
        error.message("models/ball.mdl"),
        "model models/ball.mdl: triangle 0 names a texture coordinate that does not exist"
    );
    let negative = MdlSpec {
        triangles: vec![[1, 0, 0xffff, 2]],
        ..MdlSpec::raven()
    };
    assert_eq!(
        hexen2(&negative),
        Err(MdlError::BadVertexIndex { triangle: 0 })
    );
}
