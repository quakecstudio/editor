// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-12 The remaining #pragma directives: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-12.

use crate::tests;
use crate::tests::fixtures::reacc::{messages, progs};

// spec FTEF-12.23: a global's literal value is read with the flags in force where it stands:
// under `qccx` a hexadecimal number is the float whose bits it is
#[test]
fn a_literal_value_is_read_with_its_flags() {
    let progs = tests::fte_progs(
        "#pragma flag enable qccx\nfloat f = 0x3f800000;\nfloat h;\nvoid() g = { h = f; };\n",
    );
    let ofs = usize::try_from(tests::global(&progs, "f")).unwrap();
    assert_eq!(progs.globals[ofs].bits(), 0x3f80_0000);
}

// spec FTEF-12.5: `#forcecrc` and `#pragma forcecrc` set the CRC whatever it was, so a
// `CodeSys` after either is refused
#[test]
fn forcecrc_forces_the_crc() {
    assert_eq!(progs("#forcecrc 77\nvoid() main = {};\n").crc, 77);
    assert_eq!(progs("#pragma forcecrc 78\nvoid() main = {};\n").crc, 78);
    assert_eq!(
        progs("#pragma forcecrc 1\n#forcecrc 79\nvoid() main = {};\n").crc,
        79
    );
    assert_eq!(
        messages("#forcecrc 3\nCodeSys 4;\nvoid() main = {};\n"),
        ["progs crc was already specified - only one is allowed"]
    );
    assert_eq!(progs("#forcecrc 0\nCodeSys 9;\nvoid() main = {};\n").crc, 9);
    // 0 forces nothing.
    let plain = tests::fte_progs("void() main = {};\n");
    assert_eq!(progs("#forcecrc 0\nvoid() main = {};\n").crc, plain.crc);
}
