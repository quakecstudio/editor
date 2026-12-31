// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, pr_opcodes

//! FTEQCC's opcodes (FTEF-23.1): one [`Op`] for each row of `pr_opcodes[]`, named after its
//! `OP_*` constant in `pr_comp.h`'s `qcop_e`, whose number it is. The row's `opname`, which
//! `#pragma opcode` and FTEQCC's messages use, differs from the constant for 24 of them
//! (`OP_CONV_ITOF` is `CONV_IF`); two rows share the `opname` `BITCLR_I`.

/// Makes [`Op`] from the rows of `pr_opcodes[]`: for each its name here, its `OP_*` constant and
/// its `opname`.
macro_rules! ops {
    ($($name:ident, $constant:literal, $opname:literal;)*) => {
        /// An opcode of FTEQCC's `pr_opcodes[]`; its discriminant is its `OP_*` number.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        #[repr(u16)]
        pub enum Op {
            $(
                #[doc = concat!("`", $constant, "`, `opname` `", $opname, "`.")]
                $name,
            )*
        }

        impl Op {
            /// Every opcode, in `pr_opcodes[]` order.
            pub const ALL: [Self; [$($opname),*].len()] = [$(Self::$name),*];

            /// Its row's `opname`, as `#pragma opcode` and FTEQCC's messages name it.
            #[must_use]
            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$name => $opname,)*
                }
            }
        }
    };
}

ops! {
    Done, "OP_DONE", "DONE";
    MulF, "OP_MUL_F", "MUL_F";
    MulV, "OP_MUL_V", "MUL_V";
    MulFv, "OP_MUL_FV", "MUL_FV";
    MulVf, "OP_MUL_VF", "MUL_VF";
    DivF, "OP_DIV_F", "DIV_F";
    AddF, "OP_ADD_F", "ADD_F";
    AddV, "OP_ADD_V", "ADD_V";
    SubF, "OP_SUB_F", "SUB_F";
    SubV, "OP_SUB_V", "SUB_V";
    EqF, "OP_EQ_F", "EQ_F";
    EqV, "OP_EQ_V", "EQ_V";
    EqS, "OP_EQ_S", "EQ_S";
    EqE, "OP_EQ_E", "EQ_E";
    EqFnc, "OP_EQ_FNC", "EQ_FNC";
    NeF, "OP_NE_F", "NE_F";
    NeV, "OP_NE_V", "NE_V";
    NeS, "OP_NE_S", "NE_S";
    NeE, "OP_NE_E", "NE_E";
    NeFnc, "OP_NE_FNC", "NE_FNC";
    LeF, "OP_LE_F", "LE_F";
    GeF, "OP_GE_F", "GE_F";
    LtF, "OP_LT_F", "LT_F";
    GtF, "OP_GT_F", "GT_F";
    LoadF, "OP_LOAD_F", "LOADF_F";
    LoadV, "OP_LOAD_V", "LOADF_V";
    LoadS, "OP_LOAD_S", "LOADF_S";
    LoadEnt, "OP_LOAD_ENT", "LOADF_ENT";
    LoadFld, "OP_LOAD_FLD", "LOADF_FLD";
    LoadFnc, "OP_LOAD_FNC", "LOADF_FNC";
    Address, "OP_ADDRESS", "FLDADDRESS";
    StoreF, "OP_STORE_F", "STORE_F";
    StoreV, "OP_STORE_V", "STORE_V";
    StoreS, "OP_STORE_S", "STORE_S";
    StoreEnt, "OP_STORE_ENT", "STORE_ENT";
    StoreFld, "OP_STORE_FLD", "STORE_FLD";
    StoreFnc, "OP_STORE_FNC", "STORE_FNC";
    StorepF, "OP_STOREP_F", "STOREP_F";
    StorepV, "OP_STOREP_V", "STOREP_V";
    StorepS, "OP_STOREP_S", "STOREP_S";
    StorepEnt, "OP_STOREP_ENT", "STOREP_ENT";
    StorepFld, "OP_STOREP_FLD", "STOREP_FLD";
    StorepFnc, "OP_STOREP_FNC", "STOREP_FNC";
    Return, "OP_RETURN", "RETURN";
    NotF, "OP_NOT_F", "NOT_F";
    NotV, "OP_NOT_V", "NOT_V";
    NotS, "OP_NOT_S", "NOT_S";
    NotEnt, "OP_NOT_ENT", "NOT_ENT";
    NotFnc, "OP_NOT_FNC", "NOT_FNC";
    IfI, "OP_IF_I", "IF";
    IfnotI, "OP_IFNOT_I", "IFNOT";
    Call0, "OP_CALL0", "CALL0";
    Call1, "OP_CALL1", "CALL1";
    Call2, "OP_CALL2", "CALL2";
    Call3, "OP_CALL3", "CALL3";
    Call4, "OP_CALL4", "CALL4";
    Call5, "OP_CALL5", "CALL5";
    Call6, "OP_CALL6", "CALL6";
    Call7, "OP_CALL7", "CALL7";
    Call8, "OP_CALL8", "CALL8";
    State, "OP_STATE", "STATE";
    Goto, "OP_GOTO", "GOTO";
    AndF, "OP_AND_F", "AND_F";
    OrF, "OP_OR_F", "OR_F";
    BitandF, "OP_BITAND_F", "BITAND";
    BitorF, "OP_BITOR_F", "BITOR";
    MulstoreF, "OP_MULSTORE_F", "MULSTORE_F";
    MulstoreVf, "OP_MULSTORE_VF", "MULSTORE_VF";
    MulstorepF, "OP_MULSTOREP_F", "MULSTOREP_F";
    MulstorepVf, "OP_MULSTOREP_VF", "MULSTOREP_VF";
    DivstoreF, "OP_DIVSTORE_F", "DIVSTORE_F";
    DivstorepF, "OP_DIVSTOREP_F", "DIVSTOREP_F";
    AddstoreF, "OP_ADDSTORE_F", "ADDSTORE_F";
    AddstoreV, "OP_ADDSTORE_V", "ADDSTORE_V";
    AddstorepF, "OP_ADDSTOREP_F", "ADDSTOREP_F";
    AddstorepV, "OP_ADDSTOREP_V", "ADDSTOREP_V";
    SubstoreF, "OP_SUBSTORE_F", "SUBSTORE_F";
    SubstoreV, "OP_SUBSTORE_V", "SUBSTORE_V";
    SubstorepF, "OP_SUBSTOREP_F", "SUBSTOREP_F";
    SubstorepV, "OP_SUBSTOREP_V", "SUBSTOREP_V";
    FetchGblF, "OP_FETCH_GBL_F", "FETCH_GBL_F";
    FetchGblV, "OP_FETCH_GBL_V", "FETCH_GBL_V";
    FetchGblS, "OP_FETCH_GBL_S", "FETCH_GBL_S";
    FetchGblE, "OP_FETCH_GBL_E", "FETCH_GBL_E";
    FetchGblFnc, "OP_FETCH_GBL_FNC", "FETCH_GBL_FNC";
    Cstate, "OP_CSTATE", "CSTATE";
    Cwstate, "OP_CWSTATE", "CWSTATE";
    Thinktime, "OP_THINKTIME", "THINKTIME";
    BitsetstoreF, "OP_BITSETSTORE_F", "BITSETSTORE_F";
    BitsetstorepF, "OP_BITSETSTOREP_F", "BITSETSTOREP_F";
    BitclrstoreF, "OP_BITCLRSTORE_F", "BITCLRSTORE_F";
    BitclrstorepF, "OP_BITCLRSTOREP_F", "BITCLRSTOREP_F";
    Rand0, "OP_RAND0", "RAND0";
    Rand1, "OP_RAND1", "RAND1";
    Rand2, "OP_RAND2", "RAND2";
    Randv0, "OP_RANDV0", "RANDV0";
    Randv1, "OP_RANDV1", "RANDV1";
    Randv2, "OP_RANDV2", "RANDV2";
    SwitchF, "OP_SWITCH_F", "SWITCH_F";
    SwitchV, "OP_SWITCH_V", "SWITCH_V";
    SwitchS, "OP_SWITCH_S", "SWITCH_S";
    SwitchE, "OP_SWITCH_E", "SWITCH_E";
    SwitchFnc, "OP_SWITCH_FNC", "SWITCH_FNC";
    Case, "OP_CASE", "CASE";
    Caserange, "OP_CASERANGE", "CASERANGE";
    Call1h, "OP_CALL1H", "CALL1H";
    Call2h, "OP_CALL2H", "CALL2H";
    Call3h, "OP_CALL3H", "CALL3H";
    Call4h, "OP_CALL4H", "CALL4H";
    Call5h, "OP_CALL5H", "CALL5H";
    Call6h, "OP_CALL6H", "CALL6H";
    Call7h, "OP_CALL7H", "CALL7H";
    Call8h, "OP_CALL8H", "CALL8H";
    StoreI, "OP_STORE_I", "STORE_I";
    StoreIf, "OP_STORE_IF", "STORE_IF";
    StoreFi, "OP_STORE_FI", "STORE_FI";
    AddI, "OP_ADD_I", "ADD_I";
    AddFi, "OP_ADD_FI", "ADD_FI";
    AddIf, "OP_ADD_IF", "ADD_IF";
    SubI, "OP_SUB_I", "SUB_I";
    SubFi, "OP_SUB_FI", "SUB_FI";
    SubIf, "OP_SUB_IF", "SUB_IF";
    ConvItof, "OP_CONV_ITOF", "CONV_IF";
    ConvFtoi, "OP_CONV_FTOI", "CONV_FI";
    LoadpItof, "OP_LOADP_ITOF", "CONVP_IF";
    LoadpFtoi, "OP_LOADP_FTOI", "CONVP_FI";
    LoadI, "OP_LOAD_I", "LOADF_I";
    StorepI, "OP_STOREP_I", "STOREP_I";
    StorepIf, "OP_STOREP_IF", "STOREP_IF";
    StorepFi, "OP_STOREP_FI", "STOREP_FI";
    BitandI, "OP_BITAND_I", "BITAND_I";
    BitorI, "OP_BITOR_I", "BITOR_I";
    MulI, "OP_MUL_I", "MUL_I";
    DivI, "OP_DIV_I", "DIV_I";
    EqI, "OP_EQ_I", "EQ_I";
    NeI, "OP_NE_I", "NE_I";
    IfnotS, "OP_IFNOT_S", "IFNOTS";
    IfS, "OP_IF_S", "IFS";
    NotI, "OP_NOT_I", "NOT_I";
    DivVf, "OP_DIV_VF", "DIV_VF";
    BitxorI, "OP_BITXOR_I", "BITXOR_I";
    RshiftI, "OP_RSHIFT_I", "RSHIFT_I";
    LshiftI, "OP_LSHIFT_I", "LSHIFT_I";
    Globaladdress, "OP_GLOBALADDRESS", "GLOBALADDRESS";
    AddPiw, "OP_ADD_PIW", "ADD_PIW";
    LoadaF, "OP_LOADA_F", "LOADA_F";
    LoadaV, "OP_LOADA_V", "LOADA_V";
    LoadaS, "OP_LOADA_S", "LOADA_S";
    LoadaEnt, "OP_LOADA_ENT", "LOADA_ENT";
    LoadaFld, "OP_LOADA_FLD", "LOADA_FLD";
    LoadaFnc, "OP_LOADA_FNC", "LOADA_FNC";
    LoadaI, "OP_LOADA_I", "LOADA_I";
    StoreP, "OP_STORE_P", "STORE_P";
    LoadP, "OP_LOAD_P", "LOADF_P";
    LoadpF, "OP_LOADP_F", "LOADP_F";
    LoadpV, "OP_LOADP_V", "LOADP_V";
    LoadpS, "OP_LOADP_S", "LOADP_S";
    LoadpEnt, "OP_LOADP_ENT", "LOADP_ENT";
    LoadpFld, "OP_LOADP_FLD", "LOADP_FLD";
    LoadpFnc, "OP_LOADP_FNC", "LOADP_FNC";
    LoadpI, "OP_LOADP_I", "LOADP_I";
    LeI, "OP_LE_I", "LE_I";
    GeI, "OP_GE_I", "GE_I";
    LtI, "OP_LT_I", "LT_I";
    GtI, "OP_GT_I", "GT_I";
    LeIf, "OP_LE_IF", "LE_IF";
    GeIf, "OP_GE_IF", "GE_IF";
    LtIf, "OP_LT_IF", "LT_IF";
    GtIf, "OP_GT_IF", "GT_IF";
    LeFi, "OP_LE_FI", "LE_FI";
    GeFi, "OP_GE_FI", "GE_FI";
    LtFi, "OP_LT_FI", "LT_FI";
    GtFi, "OP_GT_FI", "GT_FI";
    EqIf, "OP_EQ_IF", "EQ_IF";
    EqFi, "OP_EQ_FI", "EQ_FI";
    AddSf, "OP_ADD_SF", "ADD_SF";
    SubS, "OP_SUB_S", "SUB_S";
    StorepC, "OP_STOREP_C", "STOREP_C";
    LoadpC, "OP_LOADP_C", "LOADP_C";
    MulIf, "OP_MUL_IF", "MUL_IF";
    MulFi, "OP_MUL_FI", "MUL_FI";
    MulVi, "OP_MUL_VI", "MUL_VI";
    MulIv, "OP_MUL_IV", "MUL_IV";
    DivIf, "OP_DIV_IF", "DIV_IF";
    DivFi, "OP_DIV_FI", "DIV_FI";
    BitandIf, "OP_BITAND_IF", "BITAND_IF";
    BitorIf, "OP_BITOR_IF", "BITOR_IF";
    BitandFi, "OP_BITAND_FI", "BITAND_FI";
    BitorFi, "OP_BITOR_FI", "BITOR_FI";
    AndI, "OP_AND_I", "AND_I";
    OrI, "OP_OR_I", "OR_I";
    AndIf, "OP_AND_IF", "AND_IF";
    OrIf, "OP_OR_IF", "OR_IF";
    AndFi, "OP_AND_FI", "AND_FI";
    OrFi, "OP_OR_FI", "OR_FI";
    NeIf, "OP_NE_IF", "NE_IF";
    NeFi, "OP_NE_FI", "NE_FI";
    GstorepI, "OP_GSTOREP_I", "GSTOREP_I";
    GstorepF, "OP_GSTOREP_F", "GSTOREP_F";
    GstorepEnt, "OP_GSTOREP_ENT", "GSTOREP_ENT";
    GstorepFld, "OP_GSTOREP_FLD", "GSTOREP_FLD";
    GstorepS, "OP_GSTOREP_S", "GSTOREP_S";
    GstorepFnc, "OP_GSTOREP_FNC", "GSTOREP_FNC";
    GstorepV, "OP_GSTOREP_V", "GSTOREP_V";
    Gaddress, "OP_GADDRESS", "GADDRESS";
    GloadI, "OP_GLOAD_I", "GLOAD_I";
    GloadF, "OP_GLOAD_F", "GLOAD_F";
    GloadFld, "OP_GLOAD_FLD", "GLOAD_FLD";
    GloadEnt, "OP_GLOAD_ENT", "GLOAD_ENT";
    GloadS, "OP_GLOAD_S", "GLOAD_S";
    GloadFnc, "OP_GLOAD_FNC", "GLOAD_FNC";
    Boundcheck, "OP_BOUNDCHECK", "BOUNDCHECK";
    Unused, "OP_UNUSED", "UNUSED";
    Push, "OP_PUSH", "PUSH";
    Pop, "OP_POP", "POP";
    SwitchI, "OP_SWITCH_I", "SWITCH_I";
    GloadV, "OP_GLOAD_V", "GLOAD_V";
    IfF, "OP_IF_F", "IF_F";
    IfnotF, "OP_IFNOT_F", "IFNOT_F";
    StorefV, "OP_STOREF_V", "STOREF_V";
    StorefF, "OP_STOREF_F", "STOREF_F";
    StorefS, "OP_STOREF_S", "STOREF_S";
    StorefI, "OP_STOREF_I", "STOREF_I";
    StorepI8, "OP_STOREP_I8", "STOREP_I8";
    LoadpU8, "OP_LOADP_U8", "LOADP_U8";
    LeU, "OP_LE_U", "LE_U";
    LtU, "OP_LT_U", "LT_U";
    DivU, "OP_DIV_U", "DIV_U";
    RshiftU, "OP_RSHIFT_U", "RSHIFT_U";
    AddI64, "OP_ADD_I64", "ADD_I64";
    SubI64, "OP_SUB_I64", "SUB_I64";
    MulI64, "OP_MUL_I64", "MUL_I64";
    DivI64, "OP_DIV_I64", "DIV_I64";
    BitandI64, "OP_BITAND_I64", "BITAND_I64";
    BitorI64, "OP_BITOR_I64", "BITOR_I64";
    BitxorI64, "OP_BITXOR_I64", "BITXOR_I64";
    LshiftI64i, "OP_LSHIFT_I64I", "LSHIFT_I64I";
    RshiftI64i, "OP_RSHIFT_I64I", "RSHIFT_I64I";
    LeI64, "OP_LE_I64", "LE_I64";
    LtI64, "OP_LT_I64", "LT_I64";
    EqI64, "OP_EQ_I64", "EQ_I64";
    NeI64, "OP_NE_I64", "NE_I64";
    LeU64, "OP_LE_U64", "LE_U64";
    LtU64, "OP_LT_U64", "LT_U64";
    DivU64, "OP_DIV_U64", "DIV_U64";
    RshiftU64i, "OP_RSHIFT_U64I", "RSHIFT_U64I";
    StoreI64, "OP_STORE_I64", "STORE_I64";
    StorepI64, "OP_STOREP_I64", "STOREP_I64";
    StorefI64, "OP_STOREF_I64", "STOREF_I64";
    LoadI64, "OP_LOAD_I64", "LOADF_I64";
    LoadaI64, "OP_LOADA_I64", "LOADA_I64";
    LoadpI64, "OP_LOADP_I64", "LOADP_I64";
    ConvUi64, "OP_CONV_UI64", "CONV_UI64";
    ConvIi64, "OP_CONV_II64", "CONV_II64";
    ConvI64i, "OP_CONV_I64I", "CONV_I64I";
    ConvFd, "OP_CONV_FD", "CONV_FD";
    ConvDf, "OP_CONV_DF", "CONV_DF";
    ConvI64f, "OP_CONV_I64F", "CONV_I64F";
    ConvFi64, "OP_CONV_FI64", "CONV_FI64";
    ConvI64d, "OP_CONV_I64D", "CONV_I64D";
    ConvDi64, "OP_CONV_DI64", "CONV_DI64";
    AddD, "OP_ADD_D", "ADD_D";
    SubD, "OP_SUB_D", "SUB_D";
    MulD, "OP_MUL_D", "MUL_D";
    DivD, "OP_DIV_D", "DIV_D";
    LeD, "OP_LE_D", "LE_D";
    LtD, "OP_LT_D", "LT_D";
    EqD, "OP_EQ_D", "EQ_D";
    NeD, "OP_NE_D", "NE_D";
    StorepI16, "OP_STOREP_I16", "STOREP_I16";
    LoadpI16, "OP_LOADP_I16", "LOADP_I16";
    LoadpU16, "OP_LOADP_U16", "LOADP_U16";
    LoadpI8, "OP_LOADP_I8", "LOADP_I8";
    BitextendI, "OP_BITEXTEND_I", "BITEXTEND_I";
    BitextendU, "OP_BITEXTEND_U", "BITEXTEND_U";
    BitcopyI, "OP_BITCOPY_I", "BITCOPY_I";
    ConvUf, "OP_CONV_UF", "CONV_UF";
    ConvFu, "OP_CONV_FU", "CONV_FU";
    ConvU64d, "OP_CONV_U64D", "CONV_U64D";
    ConvDu64, "OP_CONV_DU64", "CONV_DU64";
    ConvU64f, "OP_CONV_U64F", "CONV_U64F";
    ConvFu64, "OP_CONV_FU64", "CONV_FU64";
    Numrealops, "OP_NUMREALOPS", "OP_EMULATED";
    BitsetstoreI, "OP_BITSETSTORE_I", "BITSET_I";
    BitsetstorepI, "OP_BITSETSTOREP_I", "BITSETP_I";
    BitclrstoreI, "OP_BITCLRSTORE_I", "BITCLR_I";
    MulstoreI, "OP_MULSTORE_I", "MULSTORE_I";
    DivstoreI, "OP_DIVSTORE_I", "DIVSTORE_I";
    AddstoreI, "OP_ADDSTORE_I", "ADDSTORE_I";
    SubstoreI, "OP_SUBSTORE_I", "SUBSTORE_I";
    MulstorepI, "OP_MULSTOREP_I", "MULSTOREP_I";
    DivstorepI, "OP_DIVSTOREP_I", "DIVSTOREP_I";
    AddstorepI, "OP_ADDSTOREP_I", "ADDSTOREP_I";
    SubstorepI, "OP_SUBSTOREP_I", "SUBSTOREP_I";
    MulstoreIf, "OP_MULSTORE_IF", "MULSTORE_IF";
    MulstorepIf, "OP_MULSTOREP_IF", "MULSTOREP_IF";
    DivstoreIf, "OP_DIVSTORE_IF", "DIVSTORE_IF";
    DivstorepIf, "OP_DIVSTOREP_IF", "DIVSTOREP_IF";
    AddstoreIf, "OP_ADDSTORE_IF", "ADDSTORE_IF";
    AddstorepIf, "OP_ADDSTOREP_IF", "ADDSTOREP_IF";
    SubstoreIf, "OP_SUBSTORE_IF", "SUBSTORE_IF";
    SubstorepIf, "OP_SUBSTOREP_IF", "SUBSTOREP_IF";
    MulstoreFi, "OP_MULSTORE_FI", "MULSTORE_FI";
    MulstorepFi, "OP_MULSTOREP_FI", "MULSTOREP_FI";
    DivstoreFi, "OP_DIVSTORE_FI", "DIVSTORE_FI";
    DivstorepFi, "OP_DIVSTOREP_FI", "DIVSTOREP_FI";
    AddstoreFi, "OP_ADDSTORE_FI", "ADDSTORE_FI";
    AddstorepFi, "OP_ADDSTOREP_FI", "ADDSTOREP_FI";
    SubstoreFi, "OP_SUBSTORE_FI", "SUBSTORE_FI";
    SubstorepFi, "OP_SUBSTOREP_FI", "SUBSTOREP_FI";
    MulstoreVi, "OP_MULSTORE_VI", "MULSTORE_VI";
    MulstorepVi, "OP_MULSTOREP_VI", "MULSTOREP_VI";
    LoadaStruct, "OP_LOADA_STRUCT", "LOADA_STRUCT";
    LoadpP, "OP_LOADP_P", "LOADP_P";
    StorepP, "OP_STOREP_P", "STOREP_P";
    BitnotF, "OP_BITNOT_F", "BITNOT_F";
    BitnotI, "OP_BITNOT_I", "BITNOT_I";
    EqP, "OP_EQ_P", "EQ_P";
    NeP, "OP_NE_P", "NE_P";
    LeP, "OP_LE_P", "LE_P";
    GeP, "OP_GE_P", "GE_P";
    LtP, "OP_LT_P", "LT_P";
    GtP, "OP_GT_P", "GT_P";
    AndstoreF, "OP_ANDSTORE_F", "ANDSTORE_F";
    BitclrF, "OP_BITCLR_F", "BITCLR_F";
    BitclrI, "OP_BITCLR_I", "BITCLR_I";
    BitclrV, "OP_BITCLR_V", "BITCLR_V";
    AddSi, "OP_ADD_SI", "ADD_SI";
    AddIs, "OP_ADD_IS", "ADD_IS";
    AddPf, "OP_ADD_PF", "ADD_PF";
    AddFp, "OP_ADD_FP", "ADD_FP";
    AddPi, "OP_ADD_PI", "ADD_PI";
    AddIp, "OP_ADD_IP", "ADD_IP";
    AddPu, "OP_ADD_PU", "ADD_PU";
    AddUp, "OP_ADD_UP", "ADD_UP";
    SubSi, "OP_SUB_SI", "SUB_SI";
    SubPf, "OP_SUB_PF", "SUB_PF";
    SubPi, "OP_SUB_PI", "SUB_PI";
    SubPu, "OP_SUB_PU", "SUB_PU";
    SubPp, "OP_SUB_PP", "SUB_PP";
    ModF, "OP_MOD_F", "MOD_F";
    ModI, "OP_MOD_I", "MOD_I";
    ModFi, "OP_MOD_FI", "MOD_FI";
    ModIf, "OP_MOD_IF", "MOD_IF";
    ModV, "OP_MOD_V", "MOD_V";
    BitxorF, "OP_BITXOR_F", "BITXOR_F";
    RshiftF, "OP_RSHIFT_F", "RSHIFT_F";
    LshiftF, "OP_LSHIFT_F", "LSHIFT_F";
    RshiftIf, "OP_RSHIFT_IF", "RSHIFT_IF";
    LshiftIf, "OP_LSHIFT_IF", "LSHIFT_IF";
    RshiftFi, "OP_RSHIFT_FI", "RSHIFT_FI";
    LshiftFi, "OP_LSHIFT_FI", "LSHIFT_FI";
    AndAny, "OP_AND_ANY", "AND_ANY";
    OrAny, "OP_OR_ANY", "OR_ANY";
    AddEi, "OP_ADD_EI", "ADD_EI";
    AddEf, "OP_ADD_EF", "ADD_EF";
    SubEi, "OP_SUB_EI", "SUB_EI";
    SubEf, "OP_SUB_EF", "SUB_EF";
    BitandV, "OP_BITAND_V", "BITAND_V";
    BitorV, "OP_BITOR_V", "BITOR_V";
    BitnotV, "OP_BITNOT_V", "BITNOT_V";
    BitxorV, "OP_BITXOR_V", "BITXOR_V";
    PowF, "OP_POW_F", "POW_F";
    PowI, "OP_POW_I", "POW_I";
    PowFi, "OP_POW_FI", "POW_FI";
    PowIf, "OP_POW_IF", "POW_IF";
    CrossV, "OP_CROSS_V", "CROSS_V";
    EqFld, "OP_EQ_FLD", "EQ_FLD";
    NeFld, "OP_NE_FLD", "NE_FLD";
    SpaceshipF, "OP_SPACESHIP_F", "SPACESHIP_F";
    SpaceshipS, "OP_SPACESHIP_S", "SPACESHIP_S";
    AddU, "OP_ADD_U", "ADD_U";
    SubU, "OP_SUB_U", "SUB_U";
    MulU, "OP_MUL_U", "MUL_U";
    ModU, "OP_MOD_U", "MOD_U";
    BitandU, "OP_BITAND_U", "BITAND_U";
    BitorU, "OP_BITOR_U", "BITOR_U";
    BitxorU, "OP_BITXOR_U", "BITXOR_U";
    BitnotU, "OP_BITNOT_U", "BITNOT_U";
    BitclrU, "OP_BITCLR_U", "BITCLR_U";
    LshiftU, "OP_LSHIFT_U", "LSHIFT_U";
    GeU, "OP_GE_U", "GE_U";
    GtU, "OP_GT_U", "GT_U";
    EqU, "OP_EQ_U", "EQ_U";
    NeU, "OP_NE_U", "NE_U";
    BitnotI64, "OP_BITNOT_I64", "BITNOT_I64";
    BitclrI64, "OP_BITCLR_I64", "BITCLR_I64";
    GeI64, "OP_GE_I64", "GE_I64";
    GtI64, "OP_GT_I64", "GT_I64";
    AddU64, "OP_ADD_U64", "ADD_U64";
    SubU64, "OP_SUB_U64", "SUB_U64";
    MulU64, "OP_MUL_U64", "MUL_U64";
    ModU64, "OP_MOD_U64", "MOD_U64";
    BitandU64, "OP_BITAND_U64", "BITAND_U64";
    BitorU64, "OP_BITOR_U64", "BITOR_U64";
    BitxorU64, "OP_BITXOR_U64", "BITXOR_U64";
    BitnotU64, "OP_BITNOT_U64", "BITNOT_U64";
    BitclrU64, "OP_BITCLR_U64", "BITCLR_U64";
    LshiftU64i, "OP_LSHIFT_U64I", "LSHIFT_U64I";
    GeU64, "OP_GE_U64", "GE_U64";
    GtU64, "OP_GT_U64", "GT_U64";
    EqU64, "OP_EQ_U64", "EQ_U64";
    NeU64, "OP_NE_U64", "NE_U64";
    BitandD, "OP_BITAND_D", "BITAND_D";
    BitorD, "OP_BITOR_D", "BITOR_D";
    BitxorD, "OP_BITXOR_D", "BITXOR_D";
    BitnotD, "OP_BITNOT_D", "BITNOT_D";
    BitclrD, "OP_BITCLR_D", "BITCLR_D";
    LshiftDi, "OP_LSHIFT_DI", "LSHIFT_DI";
    RshiftDi, "OP_RSHIFT_DI", "RSHIFT_DI";
    GeD, "OP_GE_D", "GE_D";
    GtD, "OP_GT_D", "GT_D";
    Wstate, "OP_WSTATE", "WSTATE";
}

/// Where a call opcode's arguments are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallPassing {
    /// Every argument in its parameter slot, `OP_CALL0` to `OP_CALL8`.
    Slots,
    /// The first two as the call's own second and third operands, the rest in their
    /// parameter slots, `OP_CALL1H` to `OP_CALL8H`.
    Operands,
}

impl CallPassing {
    /// How many of a call's first arguments are its own operands.
    #[must_use]
    pub const fn operands(self) -> usize {
        match self {
            Self::Slots => 0,
            Self::Operands => 2,
        }
    }
}

impl Op {
    /// The calls that pass every argument in a slot, by the arguments they pass.
    pub const CALLS: [Self; 9] = [
        Self::Call0,
        Self::Call1,
        Self::Call2,
        Self::Call3,
        Self::Call4,
        Self::Call5,
        Self::Call6,
        Self::Call7,
        Self::Call8,
    ];
    /// The calls of a target with `OP_CALL1H`, by the arguments they pass: `OP_CALL0` with
    /// none.
    pub const CALLS_BY_OPERANDS: [Self; 9] = [
        Self::Call0,
        Self::Call1h,
        Self::Call2h,
        Self::Call3h,
        Self::Call4h,
        Self::Call5h,
        Self::Call6h,
        Self::Call7h,
        Self::Call8h,
    ];

    /// For a call, how many arguments it passes and where they are; `None` for any other
    /// opcode.
    #[must_use]
    pub fn call(self) -> Option<(usize, CallPassing)> {
        let slots = Self::CALLS.iter().position(|&call| call == self);
        let operands = Self::CALLS_BY_OPERANDS
            .iter()
            .position(|&call| call == self);
        slots
            .map(|count| (count, CallPassing::Slots))
            .or_else(|| operands.map(|count| (count, CallPassing::Operands)))
    }

    /// Its `OP_*` number, its row of `pr_opcodes[]`.
    #[must_use]
    pub const fn number(self) -> usize {
        self as usize
    }

    /// Its number as a 16-bit statement stores it; FTE's table has far fewer rows than that.
    #[must_use]
    pub const fn statement_number(self) -> u16 {
        self as u16
    }

    /// Whether it is a jump on its first operand, `OP_IF_*` or `OP_IFNOT_*`, whose second is
    /// where it goes.
    #[must_use]
    pub const fn is_conditional_jump(self) -> bool {
        matches!(
            self,
            Self::IfI | Self::IfnotI | Self::IfS | Self::IfnotS | Self::IfF | Self::IfnotF
        )
    }

    /// Whether it is one of id's `OP_STORE_*`, which copies a value to a definition of its own
    /// type; `OP_STOREP_*`, which stores through an address, is not one, nor are FTE's stores.
    #[must_use]
    pub const fn is_vanilla_store(self) -> bool {
        matches!(
            self,
            Self::StoreF
                | Self::StoreV
                | Self::StoreS
                | Self::StoreEnt
                | Self::StoreFld
                | Self::StoreFnc
        )
    }

    /// Whether it is internal, from `OP_NUMREALOPS` on: never valid, and no `#pragma opcode`
    /// changes it (FTEF-25.2, FTEF-25.3).
    #[must_use]
    pub const fn is_internal(self) -> bool {
        self.number() >= Self::Numrealops.number()
    }

    /// The opcode a program's statement numbers `number`: one FTE's VM has a case for, below
    /// `OP_NUMREALOPS` (FTEVM-3.1); `None` for any other.
    #[must_use]
    pub fn from_number(number: u32) -> Option<Self> {
        let op = Self::ALL.get(usize::try_from(number).ok()?).copied()?;
        (!op.is_internal()).then_some(op)
    }

    /// The first opcode whose `opname` is `name`, compared exactly (`STRCMP`).
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|op| op.name() == name)
    }

    /// The first opcode whose `opname` is `name` in any case (`QC_strcasecmp`).
    #[must_use]
    pub fn named_in_any_case(name: &[u8]) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|op| op.name().as_bytes().eq_ignore_ascii_case(name))
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "test code: a failed unwrap is a failed test"
    )]

    use super::Op;

    // spec FTEF-23.1: one opcode for each row of pr_opcodes[], in order, named by its row
    #[test]
    fn each_opcode_is_its_row() {
        for (number, op) in Op::ALL.into_iter().enumerate() {
            assert_eq!(op.number(), number);
        }
        assert_eq!(Op::named("ADD_F"), Some(Op::AddF));
        assert_eq!(Op::ConvItof.name(), "CONV_IF");
        assert_eq!(Op::named("BITCLR_I"), Some(Op::BitclrstoreI));
        assert_eq!(Op::BitclrI.name(), "BITCLR_I");
        assert_eq!(Op::named_in_any_case(b"add_f"), Some(Op::AddF));
        assert_eq!(Op::named("add_f"), None);
        assert!(!Op::ConvFu64.is_internal());
        assert!(Op::Numrealops.is_internal());
    }

    // spec FTEVM-3.1: a statement names each of FTE's 282 opcodes, 0 to 281, and no more
    #[test]
    fn a_statement_names_the_real_opcodes() {
        const REAL_OPS: u32 = 282;
        for number in 0..REAL_OPS {
            let op = Op::from_number(number).unwrap();
            assert_eq!(u32::try_from(op.number()).unwrap(), number);
        }
        assert_eq!(Op::from_number(REAL_OPS), None);
        assert_eq!(Op::from_number(u32::MAX), None);
    }

    // No spec statement: L-269, the six stores id's opcodes have, and none of the rest
    #[test]
    fn id_has_six_stores() {
        let stores: Vec<Op> = Op::ALL
            .into_iter()
            .filter(|op| op.is_vanilla_store())
            .collect();
        assert_eq!(
            stores,
            [
                Op::StoreF,
                Op::StoreV,
                Op::StoreS,
                Op::StoreEnt,
                Op::StoreFld,
                Op::StoreFnc
            ]
        );
    }
}
