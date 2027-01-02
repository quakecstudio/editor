// SPDX-License-Identifier: GPL-3.0-or-later

//! Reading the scripts that say how the models of an FTE game are drawn.

use qc_progs::ModelFormats;
use qs_render::MaterialFiles;
use qs_sim::World;
use qs_vfs::{StdFs, Vfs};

/// The scripts of materials that the game on `search_path` has (FTEMAT-2.2), which may ask for the
/// settings of `world`. Only an engine that reads FTE's models has any.
pub(super) fn materials(
    search_path: &Vfs<StdFs>,
    formats: ModelFormats,
    world: &World,
) -> MaterialFiles {
    let mut materials = MaterialFiles::default();
    match formats {
        ModelFormats::Id => return materials,
        ModelFormats::Fte => {}
    }
    let files = search_path.files();
    for (folder, extension, dialect) in MaterialFiles::FOLDERS {
        for file in &files {
            let name = file.name().to_ascii_lowercase();
            let in_folder = name
                .strip_prefix(folder.as_bytes())
                .and_then(|rest| rest.strip_prefix(b"/"));
            let is_script = in_folder
                .is_some_and(|rest| !rest.contains(&b'/') && rest.ends_with(extension.as_bytes()));
            if is_script && let Ok(Some(text)) = search_path.load(file.name()) {
                materials.add(text.into_bytes(), dialect);
            }
        }
    }
    materials.follow_settings(world.settings());
    materials
}
