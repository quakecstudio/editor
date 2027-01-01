// SPDX-License-Identifier: GPL-3.0-or-later

//! Test maps, each a BSP built from a spec of its planes, nodes, leaves and clipnodes, and test
//! folders of files.

pub(crate) mod folder;

use qs_bsp::{
    BSP_HEADER_LUMPS, BSP_HEADNODE_SLOTS, BSP_NUM_AMBIENTS, Bsp, BspFormat, BspVersion, ClipNode,
    Leaf, Lump, Model, Node, Plane,
};

pub(crate) const CONTENTS_EMPTY: i32 = -1;
pub(crate) const CONTENTS_SOLID: i32 = -2;

pub(crate) fn plane(normal: [f32; 3], dist: f32, plane_type: i32) -> Plane {
    let signbits = normal
        .iter()
        .enumerate()
        .map(|(i, &n)| u8::from(n < 0.0) << i)
        .sum();
    Plane {
        normal,
        dist,
        plane_type,
        signbits,
    }
}

fn leaf(contents: i32) -> Leaf {
    Leaf {
        contents,
        visofs: -1,
        mins: [0.0; 3],
        maxs: [0.0; 3],
        firstmarksurface: 0,
        nummarksurfaces: 0,
        ambient_level: [0; BSP_NUM_AMBIENTS],
    }
}

pub(crate) fn node(planenum: usize, children: [i32; 2]) -> Node {
    Node {
        planenum,
        children,
        mins: [0.0; 3],
        maxs: [0.0; 3],
        firstface: 0,
        numfaces: 0,
    }
}

/// A test map: what each part of its tree is.
#[derive(Clone)]
pub(crate) struct MapSpec {
    /// The planes.
    pub(crate) planes: Vec<Plane>,
    /// The drawing nodes; a child `-1 - c` is leaf `c`.
    pub(crate) nodes: Vec<Node>,
    /// The leaves' contents; leaf 0 is solid.
    pub(crate) leafs: Vec<i32>,
    /// The clipnodes of hulls 1 and 2.
    pub(crate) clipnodes: Vec<ClipNode>,
    /// The visibility lump and, for each leaf, where its row starts (-1 for none); empty, no
    /// leaf has a row and every leaf sees every other (BSP-6).
    pub(crate) visibility: Vec<u8>,
    /// Each leaf's `visofs`, when [`MapSpec::visibility`] is not empty.
    pub(crate) visofs: Vec<i32>,
    /// The bounds of each brush model after the world's, `*1` first; each uses the world's
    /// nodes and clipnodes.
    pub(crate) submodels: Vec<([f32; 3], [f32; 3])>,
    /// The game the map is for.
    pub(crate) format: BspFormat,
}

impl Default for MapSpec {
    /// A floor at z = 0 that is solid below, and, for hulls 1 and 2, at z = 24.
    fn default() -> Self {
        Self {
            planes: vec![
                plane([0.0, 0.0, 1.0], 0.0, 2),
                plane([0.0, 0.0, 1.0], 24.0, 2),
            ],
            nodes: vec![node(0, [-2, -1])],
            leafs: vec![CONTENTS_SOLID, CONTENTS_EMPTY],
            clipnodes: vec![ClipNode {
                planenum: 1,
                children: [CONTENTS_EMPTY, CONTENTS_SOLID],
            }],
            visibility: Vec::new(),
            visofs: Vec::new(),
            submodels: Vec::new(),
            format: BspFormat::Quake,
        }
    }
}

pub(crate) fn bsp(spec: &MapSpec) -> Bsp<'static> {
    Bsp {
        version: BspVersion::Bsp29,
        format: spec.format,
        lumps: [Lump::default(); BSP_HEADER_LUMPS],
        bytes: &[],
        entity_lump: b"",
        planes: spec.planes.clone(),
        textures: Vec::new(),
        vertexes: Vec::new(),
        visibility: Box::leak(spec.visibility.clone().into_boxed_slice()),
        nodes: spec.nodes.clone(),
        texinfo: Vec::new(),
        faces: Vec::new(),
        lighting: b"",
        clipnodes: spec.clipnodes.clone(),
        leafs: spec
            .leafs
            .iter()
            .enumerate()
            .map(|(n, &c)| Leaf {
                visofs: spec.visofs.get(n).copied().unwrap_or(-1),
                ..leaf(c)
            })
            .collect(),
        marksurfaces: Vec::new(),
        edges: Vec::new(),
        surfedges: Vec::new(),
        models: core::iter::once(Model {
            mins: [-1000.0, -1000.0, -1000.0],
            maxs: [1000.0, 500.0, 1000.0],
            origin: [0.0; 3],
            headnode: [0; BSP_HEADNODE_SLOTS],
            visleafs: if spec.visibility.is_empty() {
                0
            } else {
                spec.leafs.len().saturating_sub(1).try_into().unwrap_or(0)
            },
            firstface: 0,
            numfaces: 0,
            radius: 0.0,
        })
        .chain(spec.submodels.iter().map(|&(mins, maxs)| Model {
            mins,
            maxs,
            origin: [0.0; 3],
            headnode: [0; BSP_HEADNODE_SLOTS],
            visleafs: 0,
            firstface: 0,
            numfaces: 0,
            radius: 0.0,
        }))
        .collect(),
    }
}
