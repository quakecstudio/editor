// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake-Tools@c0d1b91c74eb654365ac7755bc837e497caaca73: qcc/qcc.c, main, BspModels, CopyFiles, CopyFile, PackFile
// Ported from id-Software/Quake-Tools@c0d1b91c74eb654365ac7755bc837e497caaca73: qcc/cmdlib.c, CheckParm, DefaultExtension
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qccmain.c, QCC_main

//! What a module's compiler options do around its build (PRJ-2.18): under FTEQCC's dialects
//! the warnings its command line gives and its help (FTEF-14.89); under id's, `qcc`'s help and,
//! after compiling, `-asm`'s listing, `-bspmodels`' maps and `-copy` and `-pak`'s copies of the
//! files the program precaches (QC-25.8, QC-26.6, QC-26.7); and FTEQCC's `filetimes`, which
//! compiles only when a file is newer than the program (FTEF-21.43).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use qc_codegen::{Compiled, Precache};
use qc_preproc::{CommandLine, FTEQCC_HELP, FlagSettings, FteFlag};
use qs_bytes::crc::crc_block;

use crate::build::{Gravity, PlaceForm, Reported};

/// `qcc -help`'s text, printed instead of compiling.
pub(crate) const ID_HELP: &str = "qcc looks for progs.src in the current directory.\n\
to look in a different directory: qcc -src <directory>\n\
to build a clean data tree: qcc -copy <srcdir> <destdir>\n\
to build a clean pak file: qcc -pak <srcdir> <packfile>\n\
to bsp all bmodels: qcc -bspmodels <gamedir>\n";

/// The pak block `-pak2` collects; `-copy` and `-pak` collect block 1.
const SECOND_BLOCK: u8 = 2;

/// A module's options as its build reads them.
pub(crate) struct Around<'a> {
    /// The options, `argv` after the program's name.
    pub(crate) options: &'a [String],
    /// Whether the module is id's QuakeC, whose `qcc` reads them; FTEQCC's otherwise.
    pub(crate) compiler: Compiler,
    /// The directory the compiler runs in, which a relative path is under.
    pub(crate) base: &'a Path,
    /// FTEQCC's command line, the dialect's options and the module's.
    pub(crate) line: &'a CommandLine,
    /// The module's defines, its `quakec.toml`'s and then its options' (PRJ-2.18).
    pub(crate) defines: &'a [(String, String)],
    /// The module's include directories, its `quakec.toml`'s and then its options'.
    pub(crate) include_dirs: &'a [PathBuf],
}

/// What FTEQCC's `filetimes` found before compiling (FTEF-21.43).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FileTimes {
    /// The flag is off, or the program could not be read: the module is compiled.
    Unchecked,
    /// The module's `progs.src` is in the source form, which the flag does not read: a warning,
    /// and the module is compiled.
    Unsupported,
    /// The file of this name could not be read or is newer than the program, which is
    /// compiled.
    Changed(String),
    /// No file is newer than the program, which is left as it is.
    Unchanged,
}

/// A file the compiler reads, as `filetimes` checks it: the name `progs.src` gives it and its
/// path.
pub(crate) struct ListedFile<'a> {
    /// The name it is printed by.
    pub(crate) name: &'a str,
    /// Where it is read from.
    pub(crate) path: Option<&'a Path>,
}

/// How a module's `progs.src` lists its files (PRJ-4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SourceForm {
    /// A list of names, or a module with no `progs.src`.
    List,
    /// FTEQCC's source form, preprocessed as QuakeC (PRJ-4.4).
    Preprocessed,
}

/// The compiler a module's options are given to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Compiler {
    /// id's `qcc`.
    Qcc,
    /// FTEQCC.
    Fteqcc,
}

/// Why a file `-bspmodels`, `-copy` or `-pak` works on could not be read, made or written.
#[derive(Debug)]
pub(crate) enum StepError {
    /// The file could not be read or written: id's `Error opening NAME: WHY`.
    Open {
        /// The file.
        path: PathBuf,
        /// Why.
        why: std::io::Error,
    },
    /// `qbsp` did not compile the map.
    Qbsp(qs_map_bsp::CompileError),
    /// `light` did not light it.
    Light(qs_map_light::LightError),
}

impl core::fmt::Display for StepError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Open { path, why } => write!(f, "Error opening {}: {why}", path.display()),
            Self::Qbsp(error) => write!(f, "qbsp: {error}"),
            Self::Light(error) => write!(f, "light: {error}"),
        }
    }
}

impl StepError {
    /// The error of `path`'s `why`.
    fn open(path: &Path) -> impl FnOnce(std::io::Error) -> Self + '_ {
        move |why| Self::Open {
            path: path.to_path_buf(),
            why,
        }
    }
}

/// What a step after compiling printed and reported.
#[derive(Debug, Default)]
pub(crate) struct Done {
    /// What the compiler printed.
    pub(crate) printed: String,
    /// What it reported as errors: id's `Error`, which ends the run.
    pub(crate) problems: Vec<Reported>,
}

impl Done {
    /// `Error (message)`: the run ends.
    fn error(&mut self, message: String) {
        self.problems.push(Reported {
            form: PlaceForm::Gnu,
            place: None,
            gravity: Gravity::Error,
            code: "qcc".to_owned(),
            message,
        });
    }
}

impl Around<'_> {
    /// `CheckParm (check)`: the first option that is `check` in any case.
    fn parm(&self, check: &str) -> Option<usize> {
        self.options
            .iter()
            .position(|option| option.eq_ignore_ascii_case(check))
    }

    /// The help the compiler prints instead of compiling, when an option asks for it: id's
    /// `-?` or `-help`, FTEQCC's (FTEF-14.89).
    pub(crate) fn help(&self) -> Option<&'static str> {
        match self.compiler {
            Compiler::Qcc => {
                (self.parm("-?").is_some() || self.parm("-help").is_some()).then_some(ID_HELP)
            }
            Compiler::Fteqcc => self.line.asks_for_help().then_some(FTEQCC_HELP),
        }
    }

    /// FTEQCC's warnings and errors against "cmdline", at no place in a file (FTEF-14.89), of
    /// its whole line: an `-I` for each of the module's include directories and a `-D` for each
    /// of its defines that its options did not give, then the dialect's and its own options
    /// (PRJ-3.5).
    pub(crate) fn messages(&self) -> Vec<Reported> {
        if self.compiler == Compiler::Qcc {
            return Vec::new();
        }
        let given = CommandLine::new(self.options);
        let own_dirs = self
            .include_dirs
            .len()
            .saturating_sub(given.include_dirs().len());
        let own_defines = self.defines.len().saturating_sub(given.defines().len());
        let mut leading: Vec<Vec<u8>> = Vec::new();
        for dir in self.include_dirs.iter().take(own_dirs) {
            let mut arg = b"-I".to_vec();
            arg.extend_from_slice(dir.as_os_str().as_encoded_bytes());
            leading.push(arg);
        }
        for (name, value) in self.defines.iter().take(own_defines) {
            leading.push(format!("-D{name}={value}").into_bytes());
        }
        self.line
            .preceded_by(&leading)
            .messages()
            .into_iter()
            .map(|message| Reported {
                form: PlaceForm::Gnu,
                place: None,
                gravity: if message.code.is_error() {
                    Gravity::Error
                } else {
                    Gravity::Warning
                },
                code: message.code.as_str().to_owned(),
                message: format!("cmdline: {}", message.message),
            })
            .collect()
    }

    /// FTEQCC's `filetimes`, from `QCC_main`: off under id's compiler; with a `progs.src` in
    /// the source form (`source_form`), "-ffiletimes unsupported with this input"; otherwise,
    /// once `output` can be read, the first of `files` that cannot be read or whose time of
    /// change, in whole seconds as `stat`'s `st_mtime`, is after the program's, or else no
    /// change.
    pub(crate) fn file_times(
        &self,
        output: &Path,
        source_form: SourceForm,
        files: &[ListedFile<'_>],
    ) -> FileTimes {
        let on = self.compiler == Compiler::Fteqcc
            && self
                .line
                .flags(FlagSettings::default())
                .is_on(FteFlag::Filetimes);
        if !on {
            return FileTimes::Unchecked;
        }
        if source_form == SourceForm::Preprocessed {
            return FileTimes::Unsupported;
        }
        let seconds = |path: &Path| {
            let modified = std::fs::metadata(path).ok()?.modified().ok()?;
            Some(
                modified
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |since| since.as_secs()),
            )
        };
        let Some(program) = seconds(output) else {
            return FileTimes::Unchecked;
        };
        files
            .iter()
            .find(|file| {
                file.path
                    .and_then(seconds)
                    .is_none_or(|time| time > program)
            })
            .map_or(FileTimes::Unchanged, |file| {
                FileTimes::Changed(file.name.to_owned())
            })
    }

    /// id's `-asm NAME...`: `PrintFunction` of each name after it up to the next option, after
    /// compiling and before the program is written (QC-25.8).
    pub(crate) fn listing(&self, compiled: &Compiled) -> Done {
        let mut done = Done::default();
        let Some(at) = self.parm("-asm").filter(|_| self.compiler == Compiler::Qcc) else {
            return done;
        };
        for name in self.options.iter().skip(at.saturating_add(1)) {
            if name.starts_with('-') {
                break;
            }
            match compiled.print_function(name) {
                Ok(listing) => done.printed.push_str(&listing),
                Err(error) => {
                    done.error(error.to_string());
                    break;
                }
            }
        }
        done
    }

    /// What id's `qcc` does after writing the program: `BspModels`, then `CopyFiles`.
    pub(crate) fn after_writing(&self, compiled: &Compiled) -> Done {
        let mut done = Done::default();
        if self.compiler == Compiler::Fteqcc {
            return done;
        }
        self.bsp_models(compiled, &mut done);
        if done.problems.is_empty() {
            self.copy_files(compiled, &mut done);
        }
        done
    }

    /// `BspModels`: for each precached model whose name ends `.bsp`, `qbsp GAMEDIR/NAME ;
    /// light -extra GAMEDIR/NAME`, the map compiled with id's dialect and lit with extra
    /// sampling (QC-26.7). A tool that fails is printed and the next model compiled, as
    /// `system` goes on.
    fn bsp_models(&self, compiled: &Compiled, done: &mut Done) {
        let Some(at) = self.parm("-bspmodels") else {
            return;
        };
        let Some(gamedir) = self.options.get(at.saturating_add(1)) else {
            done.error("-bspmodels must preceed a game directory".to_owned());
            return;
        };
        for model in &compiled.precaches.models {
            let Some(stem) = model.name.strip_suffix(b".bsp") else {
                continue;
            };
            let stem = String::from_utf8_lossy(stem);
            let name = format!("{gamedir}/{stem}");
            let _infallible = writeln!(done.printed, "qbsp {name} ; light -extra {name}");
            if let Err(why) = self.bsp_model(&self.base.join(&name)) {
                let _infallible = writeln!(done.printed, "{why}");
            }
        }
    }

    /// One model's `qbsp` and `light -extra`: `NAME.map` compiled to `NAME.bsp` and lit.
    fn bsp_model(&self, name: &Path) -> Result<(), StepError> {
        let map = name.with_extension("map");
        let text = std::fs::read(&map).map_err(StepError::open(&map))?;
        let wad = qs_map::MapFile::parse(&text)
            .ok()
            .and_then(|file| file.wad_paths(qs_map::Compiler::Qbsp).into_iter().next())
            .and_then(|path| {
                std::fs::read(self.base.join(String::from_utf8_lossy(&path).as_ref())).ok()
            });
        let compiled = qs_map_bsp::Compiler::default()
            .with_dialect(qs_map_bsp::Dialect::Id)
            .compile(&text, wad.as_deref())
            .map_err(StepError::Qbsp)?;
        let lit = qs_map_light::Light::new(qs_map_light::Sampling::Extra)
            .run(&compiled.bsp)
            .map_err(StepError::Light)?;
        let bsp = name.with_extension("bsp");
        std::fs::write(&bsp, &lit.bsp).map_err(StepError::open(&bsp))
    }

    /// `CopyFiles`: with `-copy SRCDIR DESTDIR` each precached file of block 1 copied, and
    /// with `-pak SRCDIR PACKFILE`, or `-pak2` for block 2, packed in that order (QC-26.6).
    fn copy_files(&self, compiled: &Compiled, done: &mut Done) {
        let pair = |at: usize| -> Option<(String, String)> {
            let src = self.options.get(at.saturating_add(1))?;
            let dest = self.options.get(at.saturating_add(2))?;
            Some((src.clone(), dest.clone()))
        };
        let copy = self.parm("-copy").and_then(pair);
        let pak2 = self.parm("-pak2").and_then(pair);
        let (block, pak) = match pak2 {
            Some(pak) => (SECOND_BLOCK, Some(pak)),
            None => (1, self.parm("-pak").and_then(pair)),
        };
        if pak.is_none() && copy.is_none() {
            return;
        }
        let precaches = &compiled.precaches;
        let _infallible = write!(
            done.printed,
            "{:3} unique precache_sounds\n{:3} unique precache_models\n",
            precaches.sounds.len(),
            precaches.models.len()
        );
        let in_block = |list: &[Precache], prefix: &str| -> Vec<String> {
            list.iter()
                .filter(|p| p.block == block)
                .map(|p| format!("{prefix}{}", String::from_utf8_lossy(&p.name)))
                .collect()
        };
        let mut names = in_block(&precaches.sounds, "sound/");
        names.extend(in_block(&precaches.models, ""));
        names.extend(in_block(&precaches.files, ""));
        if let Some((src, dest)) = pak {
            self.pack(&with_slash(src), &default_extension(dest), &names, done);
        } else if let Some((src, dest)) = copy {
            let (src, dest) = (with_slash(src), with_slash(dest));
            for name in &names {
                let (from, to) = (format!("{src}{name}"), format!("{dest}{name}"));
                let _infallible = writeln!(done.printed, "{from} to {to}");
                if let Err(why) = self.copy_file(&from, &to) {
                    done.error(why.to_string());
                    return;
                }
            }
        }
    }

    /// `CopyFile`: `from` copied to `to`, its directories made.
    fn copy_file(&self, from: &str, to: &str) -> Result<(), StepError> {
        let bytes =
            std::fs::read(self.base.join(from)).map_err(StepError::open(Path::new(from)))?;
        let path = self.base.join(to);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(StepError::open(dir))?;
        }
        std::fs::write(&path, bytes).map_err(StepError::open(Path::new(to)))
    }

    /// `PackFile` of each name from `src`, in order, into `pak`, with its listing and summary.
    fn pack(&self, src: &str, pak: &str, names: &[String], done: &mut Done) {
        let path: PathBuf = self.base.join(pak);
        // `SafeOpenWrite` makes the pak and `SafeWrite` its header before any file is read.
        if let Err(e) = std::fs::write(&path, [0; PAK_HEADER]) {
            done.error(format!("Error opening {pak}: {e}"));
            return;
        }
        let mut files: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
        for name in names {
            let from = format!("{src}{name}");
            let bytes = match std::fs::read(self.base.join(&from)) {
                Ok(bytes) => bytes,
                Err(e) => {
                    // `Error` stops the run with the pak as `PackFile` left it: the header and
                    // the files before this one, with no directory.
                    let mut partial = vec![0; PAK_HEADER];
                    for (_, bytes) in &files {
                        partial.extend_from_slice(bytes);
                    }
                    if let Err(write) = std::fs::write(&path, &partial) {
                        done.error(format!("Error opening {pak}: {write}"));
                    }
                    done.error(format!("Error opening {from}: {e}"));
                    return;
                }
            };
            let _infallible = writeln!(done.printed, "{name:>64} : {:7}", bytes.len());
            files.push((name.as_bytes().to_vec(), bytes));
        }
        let archive = match qs_pak::write_pak_in_order(&files) {
            Ok(archive) => archive,
            Err(e) => {
                done.error(format!("{pak}: {e}"));
                return;
            }
        };
        let packed: usize = files.iter().map(|(_, bytes)| bytes.len()).sum();
        let directory = archive
            .get(
                archive
                    .len()
                    .saturating_sub(files.len().saturating_mul(PAK_ENTRY))..,
            )
            .unwrap_or_default();
        let crc = crc_block(directory);
        if let Err(e) = std::fs::write(&path, &archive) {
            done.error(format!("Error opening {pak}: {e}"));
            return;
        }
        let _infallible = writeln!(
            done.printed,
            "{} files packed in {packed} bytes ({crc} crc)",
            files.len()
        );
    }
}

/// The bytes of one directory entry of a PAK, `dpackfile_t`.
const PAK_ENTRY: usize = 64;

/// The bytes of a PAK's header, `packheader_t`.
const PAK_HEADER: usize = 12;

/// `strcat (dir, "/")` unless the directory ends in `/`.
fn with_slash(mut dir: String) -> String {
    if !dir.ends_with('/') {
        dir.push('/');
    }
    dir
}

/// `DefaultExtension (path, ".pak")`: `.pak` added unless a `.` stands after the last `/`, the
/// first byte not looked at.
fn default_extension(mut path: String) -> String {
    let bytes = path.as_bytes();
    let mut has = false;
    for &byte in bytes.iter().skip(1).rev() {
        if byte == b'/' {
            break;
        }
        if byte == b'.' {
            has = true;
            break;
        }
    }
    if !has {
        path.push_str(".pak");
    }
    path
}

#[cfg(test)]
mod tests;
