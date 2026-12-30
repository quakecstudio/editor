// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/fs.c, FS_ReadDefaultManifest, FS_IdentifyDefaultGame, FS_GenerateLegacyManifest, FS_AppendManifestGameArguments, FS_ReloadPackFilesFlags, FS_AddGameDirectory, FS_AddSingleGameDirectory, FS_AddPathHandle, FS_AddDataFiles, FS_AddSingleDataFile, FS_FLocateFile, FS_GetCleanPath
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, COM_CheckRegistered, COM_CleanUpPath

//! FTE's search path: the game it plays (FS-7), the folders and the packs it searches (FS-8), and
//! how it finds a file in them (FS-9).

use std::io::{Cursor, Read, Seek};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use qs_pak::Pak;

use crate::archive::{Archive, Contents, EntryNumber};
use crate::host::resolve;
use crate::zip::Index;
use crate::{
    Directory, DirectoryKind, Element, EntryKind, FS_POP_PATH, FileRef, H2_GAMENAME,
    H2_MISSION_PACK, Hexen2Edition, HostFs, Location, MissionPack, RRE_KPF, Rules, Vfs,
    com_check_parm, value,
};

mod games;
mod manifest;
#[cfg(test)]
mod tests;

use games::{GAMES, Game};
use manifest::{Folder, Holds, Manifest, Part, Told};

/// The names of the manifests looked for in the base directory, the engine's own first.
const MANIFESTS: [&str; 2] = ["fteqw", "default"];

/// The file in a folder that names its packs in their order.
const PACK_LIST: &[u8] = b"pak.lst";

/// The pack beside QuakeSpasm, without its extension.
const QUAKESPASM_PACK: &str = "quakespasm";

/// How deep packs may lie in packs. FTE has no limit, and never comes to the end of a pack that
/// holds itself.
const MOST_NESTED: usize = 8;

/// How many links are followed one after another.
const MOST_LINKS: u8 = 4;

/// The longest name of a link's target.
const LONGEST_LINK: u64 = 128;

/// The kinds of pack a folder is searched for, in this order.
const KINDS: [(&str, PackKind); 8] = [
    ("pak", PackKind::Pak),
    ("pk3", PackKind::Zip),
    ("pk4", PackKind::Zip),
    ("pkz", PackKind::Zip),
    ("pkx", PackKind::Zip),
    ("iwd", PackKind::Zip),
    ("kpf", PackKind::Zip),
    ("pk3dir", PackKind::Folder),
];

/// What a pack is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PackKind {
    Pak,
    Zip,
    /// A folder with the name of a pack.
    Folder,
}

/// Whether the game's own folders make a file deeper (FS-9.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BaseFolders {
    /// Each one does, as a mod's folder does.
    Counted,
    /// All of them are as deep as each other.
    Level,
}

/// What FTE knows of the game that a search path is for (FS-7).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FteqwGame {
    title: String,
    protocol: String,
    config: String,
    commands: String,
    after_defaults: String,
    public_folder: String,
    /// How many elements, from the end of the search path, are the game's own folders and their
    /// packs.
    base_elements: usize,
    messages: Vec<String>,
}

impl FteqwGame {
    /// The game's name for a person: the setting `fs_gamename`.
    #[must_use]
    pub fn title(&self) -> &str {
        &self.title
    }

    /// The name that servers and clients of the game look for each other by: the setting
    /// `com_protocolname`.
    #[must_use]
    pub fn protocol(&self) -> &str {
        &self.protocol
    }

    /// The file that the game's settings are saved in.
    #[must_use]
    pub fn config(&self) -> &str {
        &self.config
    }

    /// The console commands that the game starts with, before any file is run.
    #[must_use]
    pub fn commands(&self) -> &str {
        &self.commands
    }

    /// The console commands that run after the game's `default.cfg`.
    #[must_use]
    pub fn after_defaults(&self) -> &str {
        &self.after_defaults
    }

    /// The folder that other computers are told the game is in.
    #[must_use]
    pub fn public_folder(&self) -> &str {
        &self.public_folder
    }

    /// What FTE says about the manifest and the packs, a line each.
    #[must_use]
    pub fn messages(&self) -> &[String] {
        &self.messages
    }
}

impl<H: HostFs> Vfs<H> {
    /// FTE's search path for the command-line `args`, where `default_basedir` is the base
    /// directory with no `-basedir`. A pack that cannot be read is left out, with a message.
    ///
    /// Implements FS-7 and FS-8.
    pub fn fteqw<S: AsRef<str>>(host: H, args: &[S], default_basedir: &str) -> Self {
        let args: Vec<&str> = args.iter().map(AsRef::as_ref).collect();
        let basedir = com_check_parm(&args, "-basedir").and_then(|index| value(&args, index));
        let basedir = basedir.unwrap_or(default_basedir);
        let basedir = basedir.trim_end_matches(['/', '\\']);
        let root = if basedir.is_empty() { "/" } else { basedir };
        let mut vfs = Self::empty(host, root, Rules::Fteqw);
        let manifest = vfs.fs_read_default_manifest(&args);
        vfs.fteqw = Some(Box::new(FteqwGame {
            title: manifest.title.unwrap_or_else(|| "FTE".to_owned()),
            protocol: manifest.protocol.unwrap_or_else(|| "FTE".to_owned()),
            config: manifest.config,
            commands: manifest.commands.unwrap_or_default(),
            after_defaults: manifest.after_defaults,
            public_folder: String::new(),
            base_elements: 0,
            messages: manifest.messages,
        }));
        vfs.add_folders(&manifest.folders);
        vfs.registered = vfs.find(FS_POP_PATH.as_bytes()).is_some();
        let is_base = |name: &str| {
            let mut folders = manifest.folders.iter();
            folders.any(|folder| folder.part == Part::Base && folder.name == name)
        };
        if is_base(H2_GAMENAME) {
            vfs.edition = Some(if vfs.registered {
                Hexen2Edition::Registered
            } else {
                Hexen2Edition::Demo
            });
            if is_base(H2_MISSION_PACK) {
                vfs.mission_pack = MissionPack::Present;
            }
        }
        vfs
    }

    /// What FTE knows of the game, or `None` for a search path of another engine's.
    #[must_use]
    pub fn fteqw_game(&self) -> Option<&FteqwGame> {
        self.fteqw.as_deref()
    }

    /// The manifest of the game in the base directory, with the folders that `args` add (FS-7.1
    /// to FS-7.5).
    fn fs_read_default_manifest(&self, args: &[&str]) -> Manifest {
        let given = com_check_parm(args, "-manifest").and_then(|index| value(args, index));
        let given = given.and_then(|path| {
            let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
            let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
            self.read_manifest(Path::new(path), stem)
        });
        let mut games = GAMES.iter();
        let option = games.find(|game| {
            let mut args = args.iter();
            args.any(|arg| arg.strip_prefix('-') == Some(game.name))
        });
        let mut manifest = given.unwrap_or_else(|| match option {
            Some(game) => self.fs_generate_legacy_manifest(game),
            None => MANIFESTS
                .iter()
                .find_map(|stem| self.manifest_beside(stem))
                .or_else(|| {
                    let mut games = GAMES.iter();
                    games
                        .find(|game| self.fs_dir_has_game(game))
                        .map(|game| self.fs_generate_legacy_manifest(game))
                })
                .unwrap_or_default(),
        });
        for (option, part) in [
            ("-basegame", Part::Base),
            ("-game", Part::Mod),
            ("+gamedir", Part::Mod),
        ] {
            let places = args.iter().enumerate().filter(|(_, arg)| **arg == option);
            for folder in places.filter_map(|(index, _)| value(args, index)) {
                manifest.add_folder(folder, part);
            }
        }
        manifest
    }

    /// The manifest `game` has in the base directory, or else the one FTE makes up for it.
    fn fs_generate_legacy_manifest(&self, game: &Game) -> Manifest {
        self.manifest_beside("default")
            .filter(|manifest| {
                let name = manifest.game.as_deref().unwrap_or_default();
                name.eq_ignore_ascii_case(game.name)
            })
            .unwrap_or_else(|| Manifest::of_game(game))
    }

    /// The manifest `stem.fmf` of the base directory.
    fn manifest_beside(&self, stem: &str) -> Option<Manifest> {
        let path = self.beside(&format!("{stem}.fmf"))?;
        self.read_manifest(&path, stem)
    }

    fn read_manifest(&self, path: &Path, stem: &str) -> Option<Manifest> {
        let mut bytes = Vec::new();
        let mut file = self.host.open(path).ok()?;
        file.read_to_end(&mut bytes).ok()?;
        Manifest::read(&String::from_utf8_lossy(&bytes), stem)
    }

    /// Whether the base directory has a file that tells `game` (FS-7.3).
    fn fs_dir_has_game(&self, game: &Game) -> bool {
        let mut telling = game.telling.iter();
        telling.any(|file| self.beside(file).is_some())
    }

    /// The base directory, as the names of what is in it begin.
    fn base_name(&self) -> &str {
        self.basedir
            .to_str()
            .unwrap_or_default()
            .trim_end_matches('/')
    }

    /// The file `path` of the base directory.
    fn beside(&self, path: &str) -> Option<PathBuf> {
        let parts: Vec<&str> = path.split('/').collect();
        resolve(&self.host, &self.basedir, &parts, EntryKind::File)
    }

    /// Adds `folders` to the search path, the game's own before the mods' (FS-8.1).
    fn add_folders(&mut self, folders: &[Folder]) {
        if let Some(path) = self.beside(RRE_KPF) {
            self.add_pack_beside(path, RRE_KPF, PackKind::Zip);
        }
        for part in [Part::Base, Part::Mod] {
            for folder in folders.iter().filter(|folder| folder.part == part) {
                match folder.holds {
                    Holds::BasePacks => {
                        let base = Element::Directory(Directory {
                            name: self.base_name().to_owned(),
                            root: self.basedir.clone(),
                            components: Vec::new(),
                            kind: DirectoryKind::Pack,
                        });
                        self.fs_add_data_files(&base, Holds::BasePacks, 0);
                    }
                    Holds::Files | Holds::FilesAndQuakeSpasm => {
                        self.add_folder(folder);
                    }
                }
            }
            if part == Part::Base {
                let elements = self.elements.len();
                if let Some(game) = &mut self.fteqw {
                    game.base_elements = elements;
                }
            }
        }
    }

    /// Adds one of the game's folders, unless it is there already.
    fn add_folder(&mut self, folder: &Folder) {
        let directory = Directory::game(self.base_name(), &folder.name);
        if self.has_element(directory.name()) {
            return;
        }
        self.game_dir.clone_from(&directory.name);
        self.game_names.push(folder.name.clone());
        if folder.told == Told::Everyone
            && let Some(game) = &mut self.fteqw
        {
            game.public_folder.clone_from(&folder.name);
        }
        self.fs_add_path_handle(Element::Directory(directory), folder.holds, 0);
    }

    fn has_element(&self, name: &str) -> bool {
        let mut elements = self.elements.iter();
        elements.any(|element| element.name().eq_ignore_ascii_case(name))
    }

    /// Adds `element` to the head of the search path, after its own packs. So its files hide
    /// theirs (FS-8.2).
    fn fs_add_path_handle(&mut self, element: Element, holds: Holds, nested: usize) {
        self.fs_add_data_files(&element, holds, nested);
        self.elements.insert(0, element);
    }

    /// Adds the packs that `holder` has (FS-8.3).
    fn fs_add_data_files(&mut self, holder: &Element, holds: Holds, nested: usize) {
        if nested >= MOST_NESTED {
            return;
        }
        let list = self.locate(holder, PACK_LIST);
        let list = list.and_then(|location| self.read_location(holder, &location));
        let list = String::from_utf8_lossy(&list.unwrap_or_default()).into_owned();
        for name in pack_names(&list) {
            let extension = name.rsplit_once('.').map_or("", |(_, extension)| extension);
            let mut kinds = KINDS.iter();
            if let Some((_, kind)) = kinds.find(|(known, _)| extension.eq_ignore_ascii_case(known))
            {
                self.fs_add_single_data_file(holder, &name, *kind, nested);
            }
        }
        let numbered = KINDS.iter().filter(|(_, kind)| *kind != PackKind::Folder);
        for (extension, kind) in numbered {
            for number in 0_u32.. {
                let name = format!("pak{number}.{extension}");
                let added = self.fs_add_single_data_file(holder, &name, *kind, nested);
                if number == 0 && holds == Holds::FilesAndQuakeSpasm {
                    let pack = format!("{QUAKESPASM_PACK}.{extension}");
                    if let Some(path) = self.beside(&pack) {
                        self.add_pack_beside(path, &pack, *kind);
                    }
                }
                if added == Added::No {
                    break;
                }
            }
        }
        for (extension, kind) in &KINDS {
            for name in self.packs_of(holder, extension, *kind) {
                self.fs_add_single_data_file(holder, &name, *kind, nested);
            }
        }
    }

    /// The names of the packs in `holder` with this extension, in the order of their letters
    /// (FS-8.4).
    fn packs_of(&self, holder: &Element, extension: &str, kind: PackKind) -> Vec<String> {
        let mut names: Vec<String> = match holder {
            Element::Directory(directory) => {
                let wanted = match kind {
                    PackKind::Pak | PackKind::Zip => EntryKind::File,
                    PackKind::Folder => EntryKind::Dir,
                };
                let path = directory.host_path(&self.host);
                let entries = path.and_then(|path| self.host.read_dir(&path).ok());
                let entries = entries.unwrap_or_default().into_iter();
                let entries = entries.filter(|entry| entry.kind.serves_as(wanted));
                entries
                    .filter_map(|entry| entry.name.into_string().ok())
                    .collect()
            }
            Element::Archive(archive) => {
                let names = archive.names().iter();
                names
                    .filter_map(|name| String::from_utf8(name.clone()).ok())
                    .collect()
            }
        };
        names.retain(|name| {
            let ending = name.rsplit_once('.').map(|(_, ending)| ending);
            ending.is_some_and(|ending| ending.eq_ignore_ascii_case(extension))
                && !name.contains('/')
                && !name.starts_with('.')
        });
        names.sort_by_cached_key(|name| name.to_ascii_lowercase());
        names
    }

    /// Adds the pack `name` of `holder`, unless it is there already.
    fn fs_add_single_data_file(
        &mut self,
        holder: &Element,
        name: &str,
        kind: PackKind,
        nested: usize,
    ) -> Added {
        let full = format!("{}/{name}", holder.name());
        if self.has_element(&full) {
            return Added::Yes;
        }
        let deeper = nested.saturating_add(1);
        let element = match (kind, holder) {
            (PackKind::Folder, Element::Directory(directory)) => {
                let mut components = directory.components.clone();
                components.push(name.to_owned());
                let folder = Directory {
                    name: full,
                    root: directory.root.clone(),
                    components,
                    kind: DirectoryKind::Pack,
                };
                if folder.host_path(&self.host).is_none() {
                    return Added::No;
                }
                Element::Directory(folder)
            }
            (PackKind::Folder, Element::Archive(_)) => return Added::No,
            (PackKind::Pak | PackKind::Zip, _) => {
                let Some(location) = self.locate(holder, name.as_bytes()) else {
                    return Added::No;
                };
                let Some(archive) = self.open_pack(holder, &location, full, kind) else {
                    return Added::No;
                };
                Element::Archive(archive)
            }
        };
        self.fs_add_path_handle(element, Holds::Files, deeper);
        Added::Yes
    }

    /// Adds the pack at `path`, which is in the base directory itself.
    fn add_pack_beside(&mut self, path: PathBuf, name: &str, kind: PackKind) {
        let name = format!("{}/{name}", self.base_name());
        let Ok(mut file) = self.host.open(&path) else {
            return;
        };
        let contents = self.read_pack(&mut file, &name, kind);
        if let Some((contents, names)) = contents
            && !self.has_element(&name)
        {
            let archive = Archive::new(name, path, contents, names, None);
            self.fs_add_path_handle(Element::Archive(archive), Holds::Files, 1);
        }
    }

    /// Opens the pack at `location` of `holder`.
    fn open_pack(
        &mut self,
        holder: &Element,
        location: &Location,
        name: String,
        kind: PackKind,
    ) -> Option<Archive> {
        match (location, holder) {
            (Location::Loose(path), _) => {
                let mut file = self.host.open(path).ok()?;
                let (contents, names) = self.read_pack(&mut file, &name, kind)?;
                Some(Archive::new(name, path.clone(), contents, names, None))
            }
            (Location::Entry(_), Element::Archive(outer)) => {
                let bytes: Arc<[u8]> = self.read_location(holder, location)?.into();
                let (contents, names) = self.read_pack(&mut Cursor::new(&bytes), &name, kind)?;
                let path = outer.path().to_path_buf();
                Some(Archive::new(name, path, contents, names, Some(bytes)))
            }
            (Location::Entry(_), Element::Directory(_)) => None,
        }
    }

    /// Reads which files a pack holds, and their names on the search path (FS-8.5).
    fn read_pack<R: Read + Seek>(
        &mut self,
        source: &mut R,
        name: &str,
        kind: PackKind,
    ) -> Option<(Contents, Vec<Vec<u8>>)> {
        match kind {
            PackKind::Folder => None,
            PackKind::Pak => match Pak::read_fteqw(source) {
                Ok(pak) => {
                    let (found, missing) = (pak.entries().len(), pak.missing_entries());
                    if missing > 0 {
                        let stated = found.saturating_add(missing);
                        self.say(format!(
                            "PAK file table truncated, only found {found} files out of {stated}"
                        ));
                    }
                    let names = pak.entries().iter();
                    let names = names.map(|entry| com_clean_up_path(entry.name())).collect();
                    Some((Contents::Pak(pak), names))
                }
                Err(_) => {
                    self.say(format!("{name} is not a pak"));
                    None
                }
            },
            PackKind::Zip => match Index::open(source) {
                Ok(zip) => {
                    let names = zip.members().iter().map(|member| {
                        let known = member.is_known().then(|| member.fteqw_name());
                        known.unwrap_or_default()
                    });
                    let names = names.collect();
                    Some((Contents::Zip(zip), names))
                }
                Err(_) => {
                    self.say(format!("Failed opening zipfile \"{name}\" corrupt?"));
                    None
                }
            },
        }
    }

    fn say(&mut self, message: String) {
        if let Some(game) = &mut self.fteqw {
            game.messages.push(message);
        }
    }

    /// Where `element` has the file `name`, in any case.
    fn locate(&self, element: &Element, name: &[u8]) -> Option<Location> {
        match element {
            Element::Archive(archive) => {
                let mut names = archive.names().iter();
                let at = names.position(|has| has.eq_ignore_ascii_case(name));
                at.map(|at| Location::Entry(EntryNumber::new(at)))
            }
            Element::Directory(directory) => {
                let name = core::str::from_utf8(name).ok()?;
                let parts: Vec<&str> = name.split('/').collect();
                directory.file(&self.host, &parts).map(Location::Loose)
            }
        }
    }

    /// The bytes at `location` of `element`, which need not be on the search path yet.
    fn read_location(&self, element: &Element, location: &Location) -> Option<Vec<u8>> {
        match (location, element) {
            (Location::Entry(index), Element::Archive(archive)) => {
                archive.read_entry(&self.host, *index).ok()
            }
            (Location::Loose(path), _) => {
                let mut bytes = Vec::new();
                self.host.open(path).ok()?.read_to_end(&mut bytes).ok()?;
                Some(bytes)
            }
            (Location::Entry(_), Element::Directory(_)) => None,
        }
    }

    /// Finds `name` as FTE does (FS-9).
    pub(crate) fn fs_flocate_file(&self, name: &[u8]) -> Option<FileRef> {
        let mut name = clean_path(name)?;
        let mut links = 0;
        loop {
            let mut elements = self.elements.iter().enumerate();
            let (element, location) =
                elements.find_map(|(at, element)| Some((at, self.locate(element, &name)?)))?;
            let file = FileRef {
                element,
                name: name.clone(),
                location,
            };
            let target = (links < MOST_LINKS).then(|| self.link_target(&file));
            let Some(target) = target.flatten() else {
                return Some(file);
            };
            name = clean_path(&target)?;
            links = links.saturating_add(1);
        }
    }

    /// The name of the file that `file` is a link to (FS-9.4).
    fn link_target(&self, file: &FileRef) -> Option<Vec<u8>> {
        let (Location::Entry(index), Some(Element::Archive(archive))) =
            (&file.location, self.elements.get(file.element))
        else {
            return None;
        };
        let short = archive
            .size_of(*index)
            .is_some_and(|size| size < LONGEST_LINK);
        if !archive.is_link(*index) || !short {
            return None;
        }
        let target = archive.read_entry(&self.host, *index).ok()?;
        let target: Vec<u8> = target
            .into_iter()
            .map(|byte| if byte == b'\\' { b'/' } else { byte })
            .collect();
        if let Some(from_the_top) = target.strip_prefix(b"/") {
            return Some(from_the_top.to_vec());
        }
        let mut folders: Vec<&[u8]> = file.name.split(|&byte| byte == b'/').collect();
        folders.pop();
        let mut rest = target.as_slice();
        while let Some(after) = rest.strip_prefix(b"../") {
            if folders.pop().is_none() {
                break;
            }
            rest = after;
        }
        folders.push(rest);
        Some(folders.join(&b'/'))
    }

    /// The search path of `package` alone: a folder of the base directory, or a pack in one, such as
    /// `id1/pak0.pak`. `None` when there is no such package.
    #[must_use]
    pub fn other_package(&self, package: &str) -> Option<Self>
    where
        H: Clone,
    {
        let mut vfs = Self::empty(self.host.clone(), self.base_name(), Rules::Fteqw);
        vfs.fteqw.clone_from(&self.fteqw);
        let folder = Directory {
            kind: DirectoryKind::Pack,
            ..Directory::game(self.base_name(), &clean_name(package)?)
        };
        if folder.host_path(&self.host).is_some() {
            vfs.elements.push(Element::Directory(folder));
        } else {
            let (_, extension) = package.rsplit_once('.')?;
            let mut kinds = KINDS.iter();
            let (_, kind) = kinds.find(|(known, _)| extension.eq_ignore_ascii_case(known))?;
            vfs.add_pack_beside(self.beside(package)?, package, *kind);
        }
        (!vfs.elements.is_empty()).then_some(vfs)
    }

    /// How deep in the search path `name` is, or `None` when it is not there: the number of the
    /// game's folders to go through, the one that has it included (FS-9.5).
    #[must_use]
    pub fn depth(&self, name: &[u8], base: BaseFolders) -> Option<usize> {
        let file = self.find(name)?;
        let base_elements = self.fteqw_game().map_or(0, |game| game.base_elements);
        // The head of the game's own folders counts as a mod's does.
        let level = self
            .elements
            .len()
            .saturating_sub(base_elements)
            .saturating_add(1);
        let through = self
            .elements
            .iter()
            .enumerate()
            .take(file.element.saturating_add(1));
        let counted = through.filter(|(at, element)| {
            let folder = matches!(element, Element::Directory(directory) if directory.kind == DirectoryKind::Game);
            folder && (base == BaseFolders::Counted || *at < level)
        });
        Some(counted.count())
    }

    /// The path of `file` that a program is told: the game folder it is in, and the packs in it,
    /// such as `id1/pak0.pak`. It is empty for a pack beside the game folders.
    #[must_use]
    pub fn package_of(&self, file: &FileRef) -> &str {
        let Some(element) = self.elements.get(file.element) else {
            return "";
        };
        let below = element.name().strip_prefix(self.base_name());
        let below = below.unwrap_or_default().trim_start_matches('/');
        match element {
            Element::Archive(_) if !below.contains('/') => "",
            Element::Archive(_) | Element::Directory(_) => below,
        }
    }
}

/// Whether a pack is on the search path now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Added {
    Yes,
    No,
}

/// The names in `pak.lst`: words, or text in quotes, with comments passed over.
fn pack_names(list: &str) -> Vec<String> {
    list.lines()
        .flat_map(|line| {
            let line = line.split_once("//").map_or(line, |(before, _)| before);
            let mut names = Vec::new();
            let mut rest = line.trim_start();
            while !rest.is_empty() {
                let (name, after) = match rest.strip_prefix('"') {
                    Some(quoted) => quoted.split_once('"').unwrap_or((quoted, "")),
                    None => rest.split_once(char::is_whitespace).unwrap_or((rest, "")),
                };
                names.push(name.to_owned());
                rest = after.trim_start();
            }
            names
        })
        .collect()
}

/// `name` as FTE looks for it, or `None` when it refuses the name (FS-9.2).
pub(crate) fn clean_path(name: &[u8]) -> Option<Vec<u8>> {
    let end = name.iter().position(|&byte| byte == 0);
    let name = name.get(..end.unwrap_or(name.len()))?;
    let mut parts = name.split(|byte| matches!(byte, b'/' | b'\\')).peekable();
    let mut clean = Vec::new();
    while let Some(part) = parts.next() {
        if part.is_empty() && !clean.is_empty() {
            continue;
        }
        let first = part.iter().find(|&&byte| byte != b' ')?;
        if *first == b'.' || part.contains(&b':') {
            return None;
        }
        clean.extend_from_slice(part);
        if parts.peek().is_some() {
            clean.push(b'/');
        }
    }
    Some(clean)
}

/// `name` of a file or a folder, cleaned (FS-9.2).
fn clean_name(name: &str) -> Option<String> {
    String::from_utf8(clean_path(name.as_bytes())?).ok()
}

/// The name a pak's file has on the search path (PAK-7.3).
fn com_clean_up_path(name: &[u8]) -> Vec<u8> {
    let slashes = name
        .iter()
        .map(|&byte| if byte == b'\\' { b'/' } else { byte });
    let mut name: Vec<u8> = slashes.collect();
    while let Some(dots) = name.windows(2).position(|pair| pair == b"..") {
        let before = name.get(..dots).unwrap_or_default();
        let slash = before.iter().rposition(|&byte| byte == b'/');
        name.drain(slash.unwrap_or(dots)..dots.saturating_add(2));
    }
    let start = name.iter().position(|&byte| byte != b'/');
    name.split_off(start.unwrap_or(name.len()))
}
