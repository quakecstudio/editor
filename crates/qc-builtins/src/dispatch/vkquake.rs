// SPDX-License-Identifier: GPL-3.0-or-later

//! vkQuake's table: the builtins that it adds to Quake's.

mod client;
mod files;
mod number;
mod send;
mod text;

use number::Extreme;
use text::{Case, Edge};

use qc_vm::Context;

use super::BaseBuiltins;
use super::parms::{
    PARM0, PARM2, read_parm, read_parm_edict, read_parm_edictnum, write_return_float,
    write_return_string, write_return_vector,
};
use crate::error::BuiltinError;
use crate::{STRINGTEMP_TEXT, math, vkstrings};

/// vkQuake's `qcextensions`, every one supported by its server's default protocol (RMQ with
/// `PEXT2_REPLACEMENTDELTAS`) and `r_fteparticles` 1 (BUILTIN-18.14).
const VKQUAKE_EXTENSIONS: [&str; 71] = [
    "DP_CON_SET",
    "DP_CON_SETA",
    "DP_CSQC_QUERYRENDERENTITY",
    "DP_ENT_ALPHA",
    "DP_ENT_COLORMOD",
    "DP_ENT_SCALE",
    "DP_ENT_TRAILEFFECTNUM",
    "DP_QC_ASINACOSATANATAN2TAN",
    "DP_QC_COPYENTITY",
    "DP_QC_CRC16",
    "DP_QC_CVAR_DEFSTRING",
    "DP_QC_CVAR_STRING",
    "DP_QC_CVAR_TYPE",
    "DP_QC_EDICT_NUM",
    "DP_QC_ENTITYDATA",
    "DP_QC_ETOS",
    "DP_QC_FINDCHAIN",
    "DP_QC_FINDCHAINFLAGS",
    "DP_QC_FINDCHAINFLOAT",
    "DP_QC_FINDFLAGS",
    "DP_QC_FINDFLOAT",
    "DP_QC_GETLIGHT",
    "DP_QC_GETSURFACE",
    "DP_QC_GETSURFACETRIANGLE",
    "DP_QC_GETSURFACEPOINTATTRIBUTE",
    "DP_QC_MINMAXBOUND",
    "DP_QC_MULTIPLETEMPSTRINGS",
    "DP_QC_RANDOMVEC",
    "DP_QC_SINCOSSQRTPOW",
    "DP_QC_SPRINTF",
    "DP_QC_STRFTIME",
    "DP_QC_STRING_CASE_FUNCTIONS",
    "DP_QC_STRINGBUFFERS",
    "DP_QC_STRINGCOLORFUNCTIONS",
    "DP_QC_STRREPLACE",
    "DP_QC_TOKENIZEBYSEPARATOR",
    "DP_QC_TRACEBOX",
    "DP_QC_TRACETOSS",
    "DP_QC_TRACE_MOVETYPES",
    "DP_QC_URI_ESCAPE",
    "DP_QC_VECTOANGLES_WITH_ROLL",
    "DP_QC_VECTORVECTORS",
    "DP_QC_WHICHPACK",
    "DP_VIEWZOOM",
    "DP_REGISTERCVAR",
    "DP_SV_BOTCLIENT",
    "DP_SV_DRAWONLYTOCLIENT",
    "DP_SV_DROPCLIENT",
    "DP_SV_NODRAWTOCLIENT",
    "DP_SV_POINTSOUND",
    "DP_SV_PRINT",
    "DP_SV_SPAWNFUNC_PREFIX",
    "DP_SV_WRITEUNTERMINATEDSTRING",
    "DP_TE_PARTICLERAIN",
    "DP_TE_PARTICLESNOW",
    "DP_TE_STANDARDEFFECTBUILTINS",
    "EXT_BITSHIFT",
    "FRIK_FILE",
    "FTE_PART_SCRIPT",
    "FTE_PART_NAMESPACES",
    "FTE_PART_NAMESPACE_EFFECTINFO",
    "FTE_QC_CHECKCOMMAND",
    "FTE_QC_CROSSPRODUCT",
    "FTE_QC_INFOKEY",
    "FTE_FORCEINFOKEY",
    "FTE_QC_INTCONV",
    "FTE_QC_MULTICAST",
    "FTE_STRINGS",
    "FTE_SV_POINTPARTICLES",
    "KRIMZON_SV_PARSECLIENTCOMMAND",
    "ZQ_QC_STRINGS",
];

/// The builtins that read or write a game's files, `fopen`, `fclose`, `fgets`, `fputs` and
/// `whichpack`, which a played server does not answer yet (BUILTIN-18.49).
const PLAYED_WITHOUT: [u32; 5] = [110, 111, 112, 113, 503];

impl BaseBuiltins {
    /// The extension builtin `number` under vkQuake's profile, when it is ported
    /// (BUILTIN-18.1); `None` sends the number on to id's table. `clientstat` (232) and
    /// `globalstat` (233) only choose what a client's stats send, so they read their last
    /// parameter, `globalstat`'s a string, and keep nothing (BUILTIN-18.5). `print` (339) only
    /// writes to the console, so it reads its strings (BUILTIN-18.13).
    pub(super) fn vkquake_extension(
        &mut self,
        number: u32,
        context: &mut Context<'_, '_>,
    ) -> Option<Result<(), BuiltinError>> {
        // BUILTIN-18.49: a played server has no files for a program yet.
        if self.engine.played.is_some() && PLAYED_WITHOUT.contains(&number) {
            return Some(self.fixme(number, context));
        }
        match number {
            8 => Some(self.b_vk_sound(context)),
            48 => Some(self.b_vk_particle(context)),
            60 => Some(Self::b_unary(context, vkstrings::sin)),
            69 => Some(self.b_vk_makestatic(context)),
            74 => Some(self.b_vk_ambientsound(context)),
            82 => Some(self.b_multicast(context)),
            80 => Some(self.b_infokey(context)),
            81 => Some(self.b_stof(context)),
            93 => Some(self.b_registercvar(context)),
            94 => Some(Self::b_extreme(context, Extreme::Min)),
            95 => Some(Self::b_extreme(context, Extreme::Max)),
            96 => Some(Self::b_bound(context)),
            97 => Some(Self::b_binary(context, vkstrings::pow)),
            99 => Some(self.b_checkextension(context)),
            110 => Some(self.b_fopen(context)),
            111 => Some(self.b_fclose(context)),
            112 => Some(self.b_fgets(context)),
            113 => Some(self.b_fputs(context)),
            114 => Some(self.b_strlen(context)),
            115 => Some(self.b_strcat(context)),
            116 => Some(self.b_substring(context)),
            118 => Some(self.b_strzone(context)),
            119 => Some(self.b_strunzone(context)),
            213 => Some(self.b_forceinfokey(context)),
            440 => Some(self.b_clientcommand(context)),
            453 => Some(self.b_dropclient(context)),
            513 => Some(write_return_vector(
                context,
                [0.0; qc_types::PROGS_VECTOR_SLOTS],
            )),
            221 => Some(self.b_strstrofs(context)),
            222 => Some(self.b_str2chr(context)),
            223 => Some(self.b_chr2str(context)),
            225 => Some(self.b_strpad(context)),
            224 => Some(self.b_strconv(context)),
            228 => Some(self.b_strncmp(context, Case::Upper)),
            229 | 230 => Some(self.b_strncmp(context, Case::Lower)),
            339 => Some(self.engine.joined_string(context, PARM0).map(|_| ())),
            441 | 514 => Some(self.b_tokenize(context)),
            442 => Some(self.b_argv(context)),
            448 => Some(self.b_cvar_string(context)),
            479 => Some(self.b_tokenizebyseparator(context)),
            515 => Some(self.b_argv_index(context, Edge::Start)),
            516 => Some(self.b_argv_index(context, Edge::End)),
            455 => Some(self.b_clienttype(context)),
            460 => Some(self.b_buf_create(context)),
            461 => Some(self.b_buf_del(context)),
            462 => Some(self.b_buf_getsize(context)),
            466 => Some(self.b_bufstr_get(context)),
            468 => Some(self.b_bufstr_add(context)),
            480 => Some(self.b_strcase(context, Case::Lower)),
            481 => Some(self.b_strcase(context, Case::Upper)),
            512 => Some(Self::b_num_for_edict(context)),
            627 => Some(self.b_sprintf(context)),
            232 => Some(read_parm(context, 2).map(|_| ())),
            245 => Some(Self::b_binary(context, vkstrings::modulo)),
            353 => Some(Self::b_wasfreed(context)),
            484 => Some(self.b_strreplace(context)),
            503 => Some(self.b_whichpack(context)),
            510 => Some(self.b_string_map(context, vkstrings::uri_escape)),
            511 => Some(self.b_string_map(context, vkstrings::uri_unescape)),
            233 => Some(self.engine.read_parm_string(context, PARM2).map(|_| ())),
            _ => None,
        }
    }

    /// `registercvar(name, value)`, vkQuake's `PF_registercvar` (BUILTIN-18.6): the value it
    /// gives a new setting is `name` again when the call has a second argument, as its
    /// `G_STRING (OFS_PARM0)` reads it, and empty when it has none.
    fn b_registercvar(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let name = self.engine.read_parm_string(context, PARM0)?;
        let value = if context.machine().argc() > 1 {
            self.engine.read_parm_string(context, PARM0)?
        } else {
            Vec::new()
        };
        self.engine.cvars.create(
            &String::from_utf8_lossy(&name),
            &String::from_utf8_lossy(&value),
        );
        Ok(())
    }

    /// `cvar_string(name)`, vkQuake's `PF_cvar_string` (BUILTIN-18.11): a new string holding
    /// the setting's text, the game's directory for `game`, and 0 for any other name.
    fn b_cvar_string(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let name = self.engine.read_parm_string(context, PARM0)?;
        let name = String::from_utf8_lossy(&name);
        let text = match self.engine.cvars.text(&name) {
            Some(text) => Some(text.as_bytes().to_vec()),
            None if name == "game" => Some(
                self.engine
                    .played
                    .as_ref()
                    .map_or_else(|| b"id1".to_vec(), |server| server.game().into_bytes()),
            ),
            None => None,
        };
        let value = match text {
            Some(mut text) => {
                text.truncate(STRINGTEMP_TEXT);
                self.engine.strings.make(text)
            }
            None => 0,
        };
        write_return_string(context, value)
    }

    /// `num_for_edict(e)`, vkQuake's `PF_num_for_edict` (BUILTIN-18.18): `e`'s number.
    fn b_num_for_edict(context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let number = read_parm_edictnum(context, PARM0)?;
        let value = u16::try_from(number.index()).map_or(f32::MAX, f32::from);
        write_return_float(context, value)
    }

    /// `checkextension(name)`, vkQuake's `PF_checkextension` (BUILTIN-18.14): 1 for a name of
    /// [`VKQUAKE_EXTENSIONS`] whose `pr_ext_NAME` setting, made with 1 if missing, is not 0; on
    /// a played server only for one it does everything of (BUILTIN-18.49).
    fn b_checkextension(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let name = self.engine.read_parm_string(context, PARM0)?;
        let name = String::from_utf8_lossy(&name);
        let answered = self
            .engine
            .played
            .as_ref()
            .is_none_or(|server| server.has_extension(&name));
        let found = if answered && VKQUAKE_EXTENSIONS.contains(&name.as_ref()) {
            let setting = format!("pr_ext_{}", name.to_ascii_lowercase());
            self.engine.cvars.create(&setting, "1");
            self.engine.cvars.text(&setting).map_or(0.0, math::q_atof) != 0.0
        } else {
            false
        };
        write_return_float(context, if found { 1.0 } else { 0.0 })
    }

    /// `wasfreed(e)`, vkQuake's `PF_WasFreed` (BUILTIN-18.35): `e` through `G_EDICT`, then 1
    /// when it is free and 0 when not.
    fn b_wasfreed(context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let edict = read_parm_edict(context, PARM0)?;
        let free = context.machine().edicts().is_free(edict) == Some(true);
        write_return_float(context, if free { 1.0 } else { 0.0 })
    }
}
