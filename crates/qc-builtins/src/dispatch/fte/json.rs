// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PR_JSON_Count, PR_JSON_Linearise, PF_json_parse, PF_json_get_value_type, PF_json_get_name, PF_json_get_integer, PF_json_get_float, PF_json_get_string, PF_json_get_child_at_index, PF_json_get_length, PF_json_find_object_child

//! The builtins that read JSON, whose values are in the program's memory (FTEBI-17).

use qc_vm::convert::{double_to_float, double_to_int};
use qs_bytes::atof::atof;

use super::{Call, Outcome};
use crate::error::BuiltinError;
use crate::fte::json::{Json, JsonType};
use crate::fte::{FteError, Function};
use crate::userinfo::atoi;

/// `sizeof(qcjson_t)`: the type, the name and eight bytes for the value.
const NODE_SIZE: usize = 16;
const NODE_BYTES: i32 = 16;

/// `qcjson_t`: a value as the program's memory holds it.
#[derive(Clone, Copy)]
struct Node {
    /// `None` for a number that is no type, which holds a program's own bytes.
    kind: Option<JsonType>,
    name: i32,
    value: [u8; 8],
}

impl Node {
    /// `json_null`: what a null pointer names.
    const NULL: Self = Self {
        kind: Some(JsonType::Null),
        name: 0,
        value: [0; 8],
    };

    fn of(bytes: &[u8]) -> Option<Self> {
        let (kind, rest) = bytes.split_first_chunk()?;
        let (name, rest) = rest.split_first_chunk()?;
        Some(Self {
            kind: JsonType::from_number(i32::from_le_bytes(*kind)),
            name: i32::from_le_bytes(*name),
            value: *rest.first_chunk()?,
        })
    }

    const fn number(&self) -> f64 {
        f64::from_le_bytes(self.value)
    }

    /// The string, or the address of the first child.
    const fn first(&self) -> i32 {
        let [a, b, c, d, ..] = self.value;
        i32::from_le_bytes([a, b, c, d])
    }

    /// How many children it has.
    fn count(&self) -> u32 {
        let [.., a, b, c, d] = self.value;
        match self.kind {
            Some(JsonType::Object | JsonType::Array) => u32::from_le_bytes([a, b, c, d]),
            _ => 0,
        }
    }

    /// The address of child `place`.
    fn child(&self, place: u32) -> i32 {
        let offset = place.cast_signed().wrapping_mul(NODE_BYTES);
        self.first().wrapping_add(offset)
    }
}

/// The nodes and names of a tree, as they are put in one block of memory.
struct Block {
    address: i32,
    nodes: Vec<u8>,
    names: Vec<u8>,
    /// Where the names start.
    names_at: i32,
    /// The first node that is not taken.
    next: i32,
}

impl Block {
    fn write(&mut self, at: i32, kind: JsonType, name: i32, value: [u8; 8]) {
        let bytes = [
            &kind.number().to_le_bytes()[..],
            &name.to_le_bytes(),
            &value,
        ]
        .concat();
        let start = at.wrapping_mul(NODE_BYTES);
        let place = usize::try_from(start)
            .ok()
            .and_then(|start| self.nodes.get_mut(start..start.saturating_add(NODE_SIZE)));
        if let Some(place) = place {
            place.copy_from_slice(&bytes);
        }
    }

    /// Puts `name` after the names, and gives its address.
    fn name(&mut self, name: &[u8]) -> i32 {
        if name.is_empty() {
            return 0;
        }
        let length = i32::try_from(self.names.len()).unwrap_or(i32::MAX);
        self.names.extend(name);
        self.names.push(0);
        self.names_at.wrapping_add(length)
    }
}

impl Call<'_, '_, '_> {
    /// Answers the functions of this module.
    pub(super) fn json(&mut self, function: Function) -> Option<Outcome> {
        Some(match function {
            Function::JsonParse => self.json_parse(),
            Function::JsonGetValueType => self
                .json_node(0)
                .and_then(|(node, bits)| self.return_int(node.kind.map_or(bits, JsonType::number))),
            Function::JsonGetName => self
                .json_node(0)
                .and_then(|(node, _)| self.return_int(node.name)),
            Function::JsonGetInteger => self.json_get_integer(),
            Function::JsonGetFloat => self.json_get_float(),
            Function::JsonGetString => self.json_node(0).and_then(|(node, _)| match node.kind {
                Some(JsonType::String) => self.return_int(node.first()),
                _ => self.return_int(0),
            }),
            Function::JsonGetChildAtIndex => self.json_get_child_at_index(),
            Function::JsonGetLength => self
                .json_node(0)
                .and_then(|(node, _)| self.return_int(node.count().cast_signed())),
            Function::JsonFindObjectChild => self.json_find_object_child(),
            _ => return None,
        })
    }

    fn json_parse(&mut self) -> Outcome {
        let text = self.string(0)?;
        let Some(root) = Json::parse(&text) else {
            return self.return_int(0);
        };
        let nodes = root.count().saturating_mul(NODE_SIZE);
        let mut names = 0_usize;
        let mut rest = vec![&root];
        while let Some(value) = rest.pop() {
            if !value.name.is_empty() {
                names = names.saturating_add(value.name.len()).saturating_add(1);
            }
            rest.extend(&value.children);
        }
        let size = i32::try_from(nodes.saturating_add(names)).unwrap_or(i32::MAX);
        let Some(address) = self.allocate(size) else {
            self.return_int(0)?;
            return self.fault(FteError::NoMemory {
                builtin: "PF_json_parse",
                size,
            });
        };
        let mut block = Block {
            address,
            nodes: vec![0; nodes],
            names: Vec::with_capacity(names),
            names_at: address.wrapping_add(i32::try_from(nodes).unwrap_or(i32::MAX)),
            next: 1,
        };
        self.place_json(&root, 0, &mut block);
        let bytes = [block.nodes, block.names].concat();
        self.context
            .machine()
            .write_memory(address.cast_unsigned(), &bytes);
        self.return_int(address)
    }

    /// `PR_JSON_Linearise`: puts `json` at node `at`, and its children after the nodes taken.
    fn place_json(&mut self, json: &Json, at: i32, block: &mut Block) {
        let name = block.name(&json.name);
        let value = match json.kind {
            JsonType::String => {
                let string = self.engine().strings.set_temp(json.text());
                i64::from(string.cast_unsigned()).to_le_bytes()
            }
            JsonType::Object | JsonType::Array => {
                let count = i32::try_from(json.children.len()).unwrap_or(i32::MAX);
                let first = block.next;
                block.next = first.wrapping_add(count);
                let [a, b, c, d] = first
                    .wrapping_mul(NODE_BYTES)
                    .wrapping_add(block.address)
                    .to_le_bytes();
                let [e, f, g, h] = count.to_le_bytes();
                for (place, child) in (first..).zip(&json.children) {
                    self.place_json(child, place, block);
                }
                [a, b, c, d, e, f, g, h]
            }
            JsonType::False | JsonType::Null => 0.0_f64.to_le_bytes(),
            JsonType::True => 1.0_f64.to_le_bytes(),
            JsonType::Number => json.number().to_le_bytes(),
        };
        block.write(at, json.kind, name, value);
    }

    /// `JSONFromQC` of parameter `n`: the value, and the bits of its type.
    fn json_node(&mut self, n: u16) -> Result<(Node, i32), BuiltinError> {
        let address = self.int(n)?;
        self.json_at(address)
    }

    fn json_at(&mut self, address: i32) -> Result<(Node, i32), BuiltinError> {
        let null = (Node::NULL, JsonType::Null.number());
        if address == 0 {
            return Ok(null);
        }
        let machine = self.context.machine_view();
        let bytes = machine.read_memory(address.cast_unsigned(), NODE_SIZE);
        let node = bytes.as_deref().and_then(|bytes| {
            let bits = i32::from_le_bytes(*bytes.first_chunk()?);
            Some((Node::of(bytes)?, bits))
        });
        match node {
            Some(node) => Ok(node),
            None => {
                self.fault(FteError::Refused("PR_JSONFromQC: bad pointer"))?;
                Ok(null)
            }
        }
    }

    fn json_get_integer(&mut self) -> Outcome {
        let (node, _) = self.json_node(0)?;
        let value = match node.kind {
            Some(JsonType::Number | JsonType::True | JsonType::False) => {
                double_to_int(node.number())
            }
            Some(JsonType::String) => atoi(&self.text_of(node.first())),
            Some(JsonType::Object | JsonType::Array | JsonType::Null) | None => 0,
        };
        self.return_int(value)
    }

    fn json_get_float(&mut self) -> Outcome {
        let (node, _) = self.json_node(0)?;
        let value = match node.kind {
            Some(JsonType::Number | JsonType::True | JsonType::False) => node.number(),
            Some(JsonType::String) => atof(&self.text_of(node.first())),
            Some(JsonType::Object | JsonType::Array | JsonType::Null) | None => 0.0,
        };
        self.return_float(double_to_float(value))
    }

    fn json_get_child_at_index(&mut self) -> Outcome {
        let (node, _) = self.json_node(0)?;
        let place = u32::try_from(self.int(1)?).ok();
        let child = place.filter(|place| *place < node.count());
        self.return_int(child.map_or(0, |place| node.child(place)))
    }

    fn json_find_object_child(&mut self) -> Outcome {
        let (parent, _) = self.json_node(0)?;
        let wanted = self.string(1)?;
        for place in 0..parent.count() {
            let address = parent.child(place);
            let (child, _) = self.json_at(address)?;
            if self.text_of(child.name) == wanted {
                return self.return_int(address);
            }
        }
        self.return_int(0)
    }
}
