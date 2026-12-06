// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use std::collections::BTreeMap;
use std::path::Path;

use super::{BuildEnv, BuildTime, CRandom, GitConstant, GitSource, popen_text, strtoull};

fn draws(mut random: CRandom) -> [i32; 4] {
    [random.draw(), random.draw(), random.draw(), random.draw()]
}

// spec FTEF-14.85: unseeded, glibc's `rand` starts 1804289383, 846930886, 1681692777,
// 1714636915
#[test]
fn glibc_rand_is_its_type_3_generator_seeded_with_1() {
    assert_eq!(
        draws(CRandom::glibc()),
        [1_804_289_383, 846_930_886, 1_681_692_777, 1_714_636_915]
    );
}

// spec FTEF-14.85: Apple's `rand` is Park-Miller's minimal standard from 1, as the pinned
// FTEQCC built on macOS writes `__RAND__` (16807, 282475249, 1622650073, 984943658); a state of
// 0 is taken as 123459876
#[test]
fn apple_rand_is_park_miller_from_1() {
    assert_eq!(
        draws(CRandom::Apple(1)),
        [16_807, 282_475_249, 1_622_650_073, 984_943_658]
    );
    let mut zero = CRandom::Apple(0);
    let mut seeded = CRandom::Apple(123_459_876);
    assert_eq!(zero.draw(), seeded.draw());
    let mut random = CRandom::Apple(1);
    let mut word: i64 = 1;
    for _ in 0..10_000 {
        word = (word * 16_807).rem_euclid(2_147_483_647);
        assert_eq!(i64::from(random.draw()), word);
    }
}

// spec FTEF-14.85: MSVC's `rand` from 1 starts 41, 18467, 6334, 26500, at most 0x7fff
#[test]
fn msvc_rand_is_its_linear_congruential_generator() {
    assert_eq!(draws(CRandom::Msvc(1)), [41, 18_467, 6_334, 26_500]);
    let mut random = CRandom::Msvc(1);
    assert!((0..1000).all(|_| (0..=0x7fff).contains(&random.draw())));
}

// spec FTEF-14.85: the generator is the host's C library's
#[test]
fn the_host_chooses_the_c_library() {
    let expected = if cfg!(windows) {
        CRandom::Msvc(1)
    } else if cfg!(target_vendor = "apple") {
        CRandom::Apple(1)
    } else {
        CRandom::glibc()
    };
    assert_eq!(CRandom::of_host(), expected);
}

// spec FTEF-14.84: `SOURCE_DATE_EPOCH` is read as `strtoull (env, NULL, 0)`
#[test]
fn the_epoch_is_read_as_strtoull_reads_it() {
    assert_eq!(strtoull(b"1700000000"), 1_700_000_000);
    assert_eq!(strtoull(b"  +42xyz"), 42);
    assert_eq!(strtoull(b"0x10"), 16);
    assert_eq!(strtoull(b"0X1f"), 31);
    assert_eq!(strtoull(b"010"), 8);
    assert_eq!(strtoull(b"09"), 0, "octal stops at the 9");
    assert_eq!(strtoull(b"0x"), 0, "no hex digit: the 0 alone");
    assert_eq!(strtoull(b"-1"), u64::MAX);
    assert_eq!(strtoull(b"99999999999999999999999"), u64::MAX);
    assert_eq!(strtoull(b"abc"), 0);
    assert_eq!(strtoull(b""), 0);
}

// spec FTEF-14.84: a nonzero epoch is shown in UTC; 0, none or past the calendar gives none,
// and the time of the machine is taken
// spec FTEF-14.83: `__TIME__` is `"%H:%M"` and `__DATE__` `"%a %d %b %Y"`, as the pinned FTEQCC
// writes them for 1700000000
#[test]
fn a_fixed_epoch_is_shown_in_utc() {
    let fixed = BuildTime::of_epoch_text("1700000000").unwrap();
    assert_eq!(fixed.time_text(), b"\"22:13\"");
    assert_eq!(fixed.date_text(), b"\"Tue 14 Nov 2023\"");
    let early = BuildTime::of_epoch_text("86400").unwrap();
    assert_eq!(
        early.date_text(),
        b"\"Fri 02 Jan 1970\"",
        "the day padded with 0"
    );
    assert_eq!(BuildTime::of_epoch_text("0"), None);
    assert_eq!(BuildTime::of_epoch_text(""), None);
    assert_eq!(BuildTime::of_epoch_text("junk"), None);
    assert_eq!(BuildTime::of_epoch_text("0x7fffffffffffffff"), None);
    let before = BuildTime::of_epoch_text("-1").unwrap();
    assert_eq!(before.date_text(), b"\"Wed 31 Dec 1969\"");
}

// spec FTEF-14.86: `popen`'s output is quoted, a quote, line feed, carriage return and `#`
// escaped, one escaped line feed then one escaped carriage return taken off the end
#[test]
fn a_commands_output_is_quoted_and_escaped() {
    assert_eq!(popen_text(b"abc\n"), b"\"abc\"");
    assert_eq!(popen_text(b"abc\r\n"), b"\"abc\"");
    assert_eq!(popen_text(b"abc\n\r"), b"\"abc\\n\"");
    assert_eq!(popen_text(b"abc\n\n"), b"\"abc\\n\"");
    assert_eq!(popen_text(b"a\"b#c"), b"\"a\\\"b\\#c\"");
    assert_eq!(popen_text(b""), b"\"\"");
}

// spec FTEF-14.86: the text is cut once at most one byte of its 253 is left; an escape may take
// the last two; a byte 0 ends its chunk of 65536
#[test]
fn a_commands_output_is_cut_to_its_buffer() {
    let long = popen_text(&[b'a'; 300]);
    assert_eq!(long.len(), 252 + 2);
    let mut near = vec![b'a'; 251];
    near.push(b'#');
    near.push(b'b');
    let near = popen_text(&near);
    assert!(
        near.ends_with(b"a\\#\""),
        "the escape fits, the next byte does not"
    );
    let mut chunks = b"ab\0cd".to_vec();
    chunks.resize(65_536, b'x');
    chunks.extend_from_slice(b"ef");
    assert_eq!(popen_text(&chunks), b"\"abef\"");
}

// spec FTEF-14.86: with no `popen`, the git constants are unknown; given outputs are quoted,
// and a command with none printed nothing
#[test]
fn the_git_constants_come_from_their_source() {
    let unknown = GitSource::Unknown;
    assert_eq!(unknown.output(GitConstant::Hash, Path::new("")), None);
    let given = GitSource::Given(BTreeMap::from([(GitConstant::Hash, b"abc123\n".to_vec())]));
    let mut env = BuildEnv::new(
        BuildTime::of_epoch_text("1").unwrap(),
        CRandom::Msvc(1),
        given,
    );
    assert_eq!(
        env.builtin_text(b"__GITHASH__", Path::new("")),
        Some(b"\"abc123\"".to_vec())
    );
    assert_eq!(
        env.builtin_text(b"__GITDESC__", Path::new("")),
        Some(b"\"\"".to_vec())
    );
    assert_eq!(env.builtin_text(b"__GITOTHER__", Path::new("")), None);
    let outputs = [
        (GitConstant::Url, "__GITURL__"),
        (GitConstant::Hash, "__GITHASH__"),
        (GitConstant::Date, "__GITDATE__"),
        (GitConstant::DateTime, "__GITDATETIME__"),
        (GitConstant::Describe, "__GITDESC__"),
    ];
    let given = outputs
        .iter()
        .map(|&(constant, name)| (constant, name.as_bytes().to_vec()))
        .collect();
    let mut env = BuildEnv::new(
        BuildTime::of_epoch_text("1").unwrap(),
        CRandom::Msvc(1),
        GitSource::Given(given),
    );
    for (_, name) in outputs {
        assert_eq!(
            env.builtin_text(name.as_bytes(), Path::new("")),
            Some(format!("\"{name}\"").into_bytes())
        );
    }
    for (name, args) in [
        (GitConstant::Url, &["remote", "get-url", "origin"][..]),
        (GitConstant::Hash, &["log", "-1", "--format=%H"][..]),
        (GitConstant::Date, &["log", "-1", "--format=%cs"][..]),
        (GitConstant::DateTime, &["log", "-1", "--format=%ci"][..]),
        (GitConstant::Describe, &["describe"][..]),
    ] {
        assert_eq!(name.args(), args);
    }
    assert_eq!(
        GitSource::of_host(),
        if cfg!(target_vendor = "apple") {
            GitSource::Unknown
        } else {
            GitSource::Run
        }
    );
}

// spec FTEF-14.86: `git` runs in the build's directory, where it finds no repository outside one
#[test]
fn git_runs_in_the_builds_directory() {
    let outside = std::env::temp_dir();
    let printed = GitSource::Run.output(GitConstant::Hash, &outside).unwrap();
    assert_eq!(printed, b"", "{}", String::from_utf8_lossy(&printed));
}

// spec FTEF-14.85: each `__RAND__` draws the next number
// spec FTEF-14.87: `__QCCVER__` names this compiler and its version
#[test]
fn the_machines_constants_are_written() {
    let mut env = BuildEnv::new(
        BuildTime::of_epoch_text("1700000000").unwrap(),
        CRandom::Msvc(1),
        GitSource::Unknown,
    );
    let dir = Path::new("");
    assert_eq!(env.builtin_text(b"__RAND__", dir), Some(b"41".to_vec()));
    assert_eq!(env.builtin_text(b"__RAND__", dir), Some(b"18467".to_vec()));
    assert_eq!(
        env.builtin_text(b"__TIME__", dir),
        Some(b"\"22:13\"".to_vec())
    );
    assert_eq!(
        env.builtin_text(b"__DATE__", dir),
        Some(b"\"Tue 14 Nov 2023\"".to_vec())
    );
    let version = env.builtin_text(b"__QCCVER__", dir).unwrap();
    assert!(version.starts_with(b"\"QuakeC Studio "));
    assert_eq!(env.builtin_text(b"__GITHASH__", dir), None);
    assert_eq!(env.builtin_text(b"__LINE__", dir), None);
}
