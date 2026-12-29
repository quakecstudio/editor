// SPDX-License-Identifier: GPL-3.0-or-later

//! Writing the classes as an FGD file, for other map editors.

use std::fmt;

use super::{EntityClass, KeyType, Shape};

/// The classes as an FGD file, the format Worldcraft, Hammer, TrenchBroom and J.A.C.K. read
/// entity definitions from: write it with `to_string` or `{}`.
#[derive(Clone, Copy, Debug)]
pub struct Fgd<'a>(pub &'a [EntityClass]);

impl fmt::Display for Fgd<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (n, class) in self.0.iter().enumerate() {
            if n > 0 {
                out.write_str("\n")?;
            }
            out.write_str(match class.shape {
                Shape::Point => "@PointClass",
                Shape::Brush => "@SolidClass",
            })?;
            if let Some([r, g, b]) = class.color {
                write!(out, " color({} {} {})", byte(r), byte(g), byte(b))?;
            }
            if let Some([[a, b, c], [d, e, f]]) = class.size {
                write!(out, " size({a} {b} {c}, {d} {e} {f})")?;
            }
            if let Some(model) = &class.model {
                write!(out, " model({{ \"path\": \"{}\" }})", quote(model))?;
            }
            let doc = class.doc.join(" ");
            writeln!(out, " = {} : \"{}\"", class.name, quote(doc.trim()))?;
            out.write_str("[\n")?;
            if !class.spawnflags.is_empty() {
                out.write_str("\tspawnflags(flags) =\n\t[\n")?;
                for flag in &class.spawnflags {
                    match &flag.name {
                        Some(name) => {
                            writeln!(out, "\t\t{} : \"{}\" : 0", flag.value, quote(name))?
                        }
                        None => writeln!(out, "\t\t{} : \"Flag {}\" : 0", flag.value, flag.value)?,
                    }
                }
                out.write_str("\t]\n")?;
            }
            for key in &class.keys {
                let ty = match (key.name.as_str(), key.ty) {
                    ("targetname", _) => "target_source",
                    ("target" | "killtarget", _) => "target_destination",
                    (_, KeyType::Float) => "float",
                    _ => "string",
                };
                write!(out, "\t{}({ty}) : \"{}\"", key.name, key.name)?;
                if let Some(default) = &key.default {
                    write!(out, " : \"{}\"", quote(default))?;
                }
                out.write_str("\n")?;
            }
            out.write_str("]\n")?;
        }
        Ok(())
    }
}

/// A colour component from 0 to 1 as a byte.
fn byte(component: f32) -> u8 {
    let scaled = (component.clamp(0.0, 1.0) * f32::from(u8::MAX)).round();
    (0..=u8::MAX)
        .find(|b| f32::from(*b) >= scaled)
        .unwrap_or(u8::MAX)
}

/// Text for an FGD string on one line: a double quote cannot be written in one, and each run of
/// space is one space.
fn quote(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace('"', "'")
}
