// SPDX-License-Identifier: GPL-3.0-or-later

//! What the clients of a program under FTEQW are sent: the messages that it writes (FTEBI-24) and
//! the texts that it shows them (FTEBI-25).

use qc_progs::{Progs, ReadOptions};

use super::engine::two_rooms;
use super::fte_players::Spec;
use super::{Running, ledge};
use crate::fixtures::MapSpec;
use crate::protocol::ProtocolVersion;
use crate::{ClientId, LoadOptions, MaxPlayers, UserCmd};

const TIC: f64 = 0.05;

/// The builtins that the programs here use. `first` and `second` are the players.
const BUILTINS: &str = "void(string s, ...) print = #339;\n\
    void(float to, float value) WriteByte = #52;\n\
    void(float to, float value) WriteChar = #53;\n\
    void(float to, float value) WriteShort = #54;\n\
    void(float to, float value) WriteLong = #55;\n\
    void(float to, float value) WriteCoord = #56;\n\
    void(float to, string value) WriteString = #58;\n\
    void(float to, entity value) WriteEntity = #59;\n\
    void(float to, string value, ...) WriteUnterminatedString = #0;\n\
    void(float to, float value) WriteFloat = #280;\n\
    void(float to, __double value) WriteDouble = #0;\n\
    void(float to, __int64 value) WriteInt64 = #0;\n\
    void(float to, __uint64 value) WriteUInt64 = #0;\n\
    void(float to, string name, optional float size) WritePicture = #501;\n\
    void(vector where, float set) multicast = #82;\n\
    void(string s, ...) bprint = #23;\n\
    void(entity e, string s, ...) sprint = #24;\n\
    void(entity e, string s, ...) centerprint = #73;\n\
    void(entity e, string s, ...) stuffcmd = #21;\n\
    void(entity e, float flags, string s, ...) stuffcmdflags = #0;\n\
    float(entity e) isbackbuffered = #0;\n\
    void(string s, ...) conprint = #0;\n\
    void(entity e, string s, ...) ex_sprint = #0;\n\
    void(string s, ...) ex_bprint = #0;\n\
    void(entity e, string s, ...) ex_centerprint = #0;\n\
    void(entity e, string s, float choices) ex_prompt = #0;\n\
    void(entity e, string s, float impulse) ex_promptchoice = #0;\n\
    void(entity e) ex_clearprompt = #0;\n\
    entity(entity e) nextent = #47;\n\
    string(float n) ftos = #26;\n\
    float dimension_send;\n.float dimension_see;\n\
    entity first, second;\n";

/// A game of two players, whose program does `calls` when it is told to.
pub(crate) struct Told {
    pub(crate) run: Running,
}

impl Told {
    pub(super) fn new(calls: &str) -> Self {
        Self::on(&ledge(), calls, "", &[])
    }

    pub(crate) fn on(map: &MapSpec, calls: &str, more: &str, settings: &[(&str, &str)]) -> Self {
        Self::with(map, calls, more, settings, LoadOptions::default())
    }

    pub(crate) fn with(
        map: &MapSpec,
        calls: &str,
        more: &str,
        settings: &[(&str, &str)],
        options: LoadOptions,
    ) -> Self {
        Self::with_slots(map, calls, more, settings, options, 2)
    }

    pub(super) fn with_slots(
        map: &MapSpec,
        calls: &str,
        more: &str,
        settings: &[(&str, &str)],
        options: LoadOptions,
        slots: i32,
    ) -> Self {
        let mut told = Self::entered(map, calls, more, settings, options, slots);
        told.sent();
        told.printed();
        told
    }

    fn entered(
        map: &MapSpec,
        calls: &str,
        more: &str,
        settings: &[(&str, &str)],
        options: LoadOptions,
        slots: i32,
    ) -> Self {
        let more = format!(
            "{BUILTINS}{more}\nfloat(string text) ConsoleCmd = {{ \
             first = nextent(world); second = nextent(first); {calls} return 1; }};"
        );
        let spec = Spec {
            more: &more,
            settings,
            ..Spec::default()
        };
        let options = LoadOptions {
            maxplayers: MaxPlayers::new(slots),
            ..options
        };
        let mut run = spec.with(map, options);
        run.connect();
        run.frames(2, TIC).unwrap();
        Self { run }
    }

    /// [`Self::on`] with what the players were sent and what was printed as they came in.
    pub(super) fn raw(map: &MapSpec, calls: &str, more: &str) -> Self {
        Self::entered(map, calls, more, &[], LoadOptions::default(), 2)
    }

    /// Has the program do its calls, and gives what each player was sent for it.
    pub(crate) fn go(&mut self) -> [Vec<u8>; 2] {
        let progs = Progs::read_with(&self.run.progs, ReadOptions::UNCHECKED).unwrap();
        self.run.world.console("go\n");
        self.run.world.execute_console(&progs);
        self.run.frames(1, TIC).unwrap();
        self.sent()
    }

    /// What each player was sent since the last call.
    pub(crate) fn sent(&mut self) -> [Vec<u8>; 2] {
        [0, 1].map(|n| {
            let id = ClientId::new(n).unwrap();
            self.run.world.take_messages(id).packets.concat()
        })
    }

    pub(crate) fn printed(&mut self) -> String {
        let out = core::mem::take(&mut self.run.world.server.console_out);
        String::from_utf8_lossy(&out).into_owned()
    }
}

/// Which of the two players was sent `bytes`.
pub(super) fn who(sent: &[Vec<u8>; 2], bytes: &[u8]) -> [bool; 2] {
    [0, 1].map(|n| sent[n].windows(bytes.len()).any(|window| window == bytes))
}

pub(super) const ALL: [bool; 2] = [true; 2];
pub(super) const NONE: [bool; 2] = [false; 2];
pub(super) const FIRST: [bool; 2] = [true, false];
pub(super) const SECOND: [bool; 2] = [false, true];

/// A text that no other message has.
const MARK: &[u8] = b"a mark\0";

/// Who gets a marked message that `multicast` sends from `place` to `set`, on `map`, where the
/// first player is at x = -400 and the second at x = 400.
fn cast(map: &MapSpec, place: &str, set: i32, settings: &[(&str, &str)]) -> [bool; 2] {
    let calls = format!(
        "first.origin = '-2000 0 100'; second.origin = '2000 0 100'; msg_entity = second; \
         WriteString(4, \"a mark\"); multicast('{place}', {set}); \
         multicast('0 0 0', 3);"
    );
    who(&Told::on(map, &calls, "", settings).go(), MARK)
}

// spec FTEBI-24.2: a place is seen by the players whose eyes the map lets see it, and by all when
// it is in the solid
// spec FTEBI-24.5: with sv_nopvs all see it, and all hear it
// spec FTEBI-24.6: who gets the message is the second parameter
#[test]
fn a_message_goes_to_who_may_see_its_place() {
    // Each room sees itself alone.
    let map = two_rooms([1, 2]);
    for set in [2, 5] {
        assert_eq!(cast(&map, "-100 0 0", set, &[]), FIRST);
        assert_eq!(cast(&map, "100 0 0", set, &[]), SECOND);
        assert_eq!(cast(&map, "100 0 0", set, &[("sv_nopvs", "1")]), ALL);
    }
    for set in [0, 1, 3, 4, 8] {
        assert_eq!(cast(&map, "100 0 0", set, &[]), ALL, "{set}");
    }
    for set in [6, 7, 9, 10] {
        assert_eq!(cast(&map, "-100 0 0", set, &[]), SECOND, "{set}");
    }
    assert_eq!(cast(&ledge(), "0 0 -100", 2, &[]), ALL, "the solid");
}

// spec FTEBI-24.6: a number that is no set of players is an error, but not without a message
#[test]
fn a_set_of_players_that_does_not_exist_is_an_error() {
    let said = |calls| {
        let mut told = Told::new(calls);
        told.go();
        told.printed()
    };
    assert!(said("WriteByte(4, 1); multicast('0 0 0', 11);").contains("11"));
    assert_eq!(said("multicast('0 0 0', 11);"), "");
}

// spec FTEBI-24.6: the length of a message to the client program is for `sv_csqcdebug`
#[test]
fn a_message_to_the_client_program_has_its_length_for_a_developer() {
    let calls = "WriteByte(4, 83); WriteString(4, \"a mark\"); multicast('0 0 0', 3);";
    let sent = Told::new(calls).go();
    assert_eq!(who(&sent, b"\x53a mark\0"), ALL);
    let sent = Told::on(&ledge(), calls, "", &[("sv_csqcdebug", "1")]).go();
    assert_eq!(who(&sent, b"\x5a\x07\0a mark\0"), ALL);
}

// spec FTEBI-24.4: a player is sent what is in a dimension that it sees
#[test]
fn a_message_is_for_the_dimensions_that_see_it() {
    let reached = |sent: i32| {
        let calls = format!(
            "first.dimension_see = 1; second.dimension_see = 6; dimension_send = {sent}; \
             WriteString(4, \"a mark\"); multicast('0 0 0', 0); dimension_send = 0;"
        );
        who(&Told::new(&calls).go(), MARK)
    };
    assert_eq!(reached(1), FIRST);
    assert_eq!(reached(4), SECOND);
    assert_eq!(reached(3), ALL);
    assert_eq!(reached(8), NONE);
    assert_eq!(reached(0), ALL);
}

// spec FTEBI-24.8: where each of the `Write` builtins writes
// spec FTEBI-24.9: `pr_nonetaccess` stops them all
// spec FTEBI-24.13: what is written between two frames goes with the next
#[test]
fn a_program_writes_to_whom_it_says() {
    let reached = |to: i32, about: &str, settings: &[(&str, &str)]| {
        let calls = format!("msg_entity = {about}; WriteString({to}, \"a mark\");");
        who(&Told::on(&ledge(), &calls, "", settings).go(), MARK)
    };
    assert_eq!(reached(0, "first", &[]), ALL);
    assert_eq!(reached(1, "second", &[]), SECOND);
    assert_eq!(reached(1, "world", &[]), NONE);
    assert_eq!(reached(2, "first", &[]), ALL);
    assert_eq!(reached(4, "first", &[]), NONE, "no multicast");
    let settings = [("pr_nonetaccess", "1")];
    for to in 0..=2 {
        assert_eq!(reached(to, "first", &settings), NONE, "{to}");
    }
}

// spec FTEBI-24.8: a destination that is not there now, or at all, is refused
#[test]
fn a_program_does_not_write_anywhere_else() {
    for (to, says) in [
        (3, "MSG_INIT can only be written in spawn functions"),
        (5, "MSG_CSQC outside of SendEntity method"),
        (6, "WriteDest: bad destination"),
    ] {
        let mut told = Told::new(&format!("WriteByte({to}, 1);"));
        told.go();
        let said = told.printed();
        assert!(said.contains(says), "{to}: {said}");
    }
}

// spec FTEBI-24.10: the parts that id's messages do not have
#[test]
fn the_parts_of_a_message() {
    for (calls, bytes) in [
        ("WriteFloat(2, 1.5);", &[0, 0, 0xc0, 0x3f][..]),
        ("WriteDouble(2, 1.0);", &[0, 0, 0, 0, 0, 0, 0xf0, 0x3f]),
        ("WriteInt64(2, -2);", &[3]),
        ("WriteUInt64(2, 128);", &[0x80, 0x80]),
        ("WriteUnterminatedString(2, \"ab\", \"c\");", b"abc"),
        ("WritePicture(2, \"gfx/pic\");", b"gfx/pic\0\0\0"),
        ("WriteEntity(2, second);", &[2, 0]),
    ] {
        let calls = format!("WriteString(2, \"<\"); {calls} WriteString(2, \">\");");
        let whole = [b"<\0", bytes, b">\0"].concat();
        assert_eq!(who(&Told::new(&calls).go(), &whole), ALL, "{calls}");
    }
}

// spec FTEBI-24.11: a developer reads of a number that does not fit
#[test]
fn a_number_that_does_not_fit_is_cut() {
    let calls = "WriteByte(2, 300); WriteChar(2, 200); WriteShort(2, -40000); \
                 WriteCoord(2, 5000); WriteByte(2, 255);";
    let options = LoadOptions {
        protocol: ProtocolVersion::NetQuake,
        ..LoadOptions::default()
    };
    let settings = [("developer", "1")];
    let mut told = Told::with(&ledge(), calls, "", &settings, options);
    let sent = told.go();
    let out = told.printed();
    for line in [
        "Write*: value 300 is outside of the required 0 to 255 range, truncating to 44\n",
        "Write*: value 200 is outside of the required -128 to 127 range, truncating to -56\n",
        "Write*: value -40000 is outside of the required -32768 to 32767 range, truncating to 25536\n",
        "WriteCoord: value 5000 is outside of the required",
    ] {
        assert!(out.contains(line), "{out}");
    }
    assert!(!out.contains("value 255"), "{out}");
    assert_eq!(who(&sent, &[44, 200, 0xc0, 0x63]), ALL);
    let mut told = Told::new(calls);
    told.go();
    assert_eq!(told.printed(), "");
}

// spec FTEBI-25.1: a print to all, on the console too, and one to a player
// spec FTEBI-25.3: an entity that is no player is told nothing
#[test]
fn a_program_prints_to_its_players() {
    let mut told = Told::new("bprint(\"to \", \"all\");");
    assert_eq!(who(&told.go(), b"\x08to all\0"), ALL);
    assert_eq!(told.printed(), "to all");
    let mut told = Told::new("sprint(second, \"to \", \"one\");");
    assert_eq!(who(&told.go(), b"\x08to one\0"), SECOND);
    assert_eq!(told.printed(), "");
    let mut told = Told::new("sprint(world, \"a mark\"); centerprint(world, \"a mark\");");
    assert_eq!(who(&told.go(), MARK), NONE);
    assert_eq!(
        told.printed(),
        "tried to sprint to a non-client\ntried to centerprint to a non-client\n"
    );
}

// spec FTEBI-25.2: a player that enters is not told what everyone is told of it
#[test]
fn a_player_is_not_told_that_it_enters() {
    let more = "void() ClientConnect = { bprint(\"a mark\"); };";
    let spec = Spec {
        more: &format!("{BUILTINS}{more}"),
        ..Spec::default()
    };
    let options = LoadOptions {
        maxplayers: MaxPlayers::new(2),
        ..LoadOptions::default()
    };
    let mut run = spec.with(&ledge(), options);
    run.connect();
    run.frames(1, TIC).unwrap();
    let mut told = Told { run };
    assert_eq!(who(&told.sent(), MARK), FIRST, "of the second alone");
}

// spec FTEBI-25.5: of the centre prints of a frame, the last is shown
#[test]
fn the_last_centre_print_of_a_frame_is_shown() {
    let sent = Told::new("centerprint(second, \"early\"); centerprint(second, \"a \", \"mark\");");
    let sent = { sent }.go();
    assert_eq!(who(&sent, b"\x1aa mark\0"), SECOND);
    assert_eq!(who(&sent, b"early"), NONE);
}

// spec FTEBI-25.6: the flags say who runs a command
#[test]
fn a_command_is_for_whom_its_flags_say() {
    let reached = |flags: i32| {
        let calls = format!("stuffcmdflags(first, {flags}, \"a \", \"mark\");");
        who(&Told::new(&calls).go(), b"\x09a mark\0")
    };
    assert_eq!(reached(0), FIRST);
    assert_eq!(reached(1), FIRST);
    assert_eq!(reached(2), NONE);
    assert_eq!(reached(4), ALL);
    assert_eq!(reached(6), NONE);
    assert_eq!(reached(8), FIRST);
    assert_eq!(reached(12), ALL);
    let sent = Told::new("stuffcmd(first, \"disconnect\\n\");").go();
    assert_eq!(who(&sent, b"disconnect"), NONE);
}

// spec FTEBI-25.7: a player of ours reads all that it is sent, and the world is none
#[test]
fn a_player_has_nothing_that_waits() {
    let mut told = Told::new("print(ftos(isbackbuffered(first)), \"\\n\"); isbackbuffered(world);");
    told.go();
    assert_eq!(told.printed(), "0\nPF_isbackbuffered: Not a client\n");
}

// spec FTEBI-25.8: the prints of the re-release have a format
// spec FTEBI-25.9: `conprint` is for the console alone
#[test]
fn a_print_with_a_format() {
    let sent = Told::new("ex_sprint(second, \"{1} {0}\", \"mark\", \"a\");").go();
    assert_eq!(who(&sent, b"\x08a mark\0"), SECOND);
    let sent = Told::new("ex_bprint(\"{} {}\", \"a\", \"mark\");").go();
    assert_eq!(who(&sent, b"\x08a mark\0"), ALL);
    let sent = Told::new("ex_centerprint(first, \"a {}\", \"mark\");").go();
    assert_eq!(who(&sent, b"\x1aa mark\0"), FIRST);
    let mut told = Told::new("conprint(\"a \", \"mark\");");
    assert_eq!(who(&told.go(), b"a mark"), NONE);
    assert_eq!(told.printed(), "a mark");
}

/// The first player's command of a move ahead and to the side.
fn pushes(told: &mut Told, forward: f32, side: f32) -> Vec<u8> {
    let cmd = UserCmd {
        forward,
        side,
        ..UserCmd::default()
    };
    told.run.world.set_command(ClientId::FIRST, cmd);
    told.run.frames(1, TIC).unwrap();
    let [first, _] = told.sent();
    first
}

// spec FTEBI-25.11: a player is shown the question, the answer that it is at and those beside it
// spec FTEBI-25.12: its moves choose
#[test]
fn a_player_answers_with_its_moves() {
    let mut told = Told::on(
        &ledge(),
        "ex_prompt(first, \"Which?\", 3); ex_promptchoice(first, \"One\", 11); \
         ex_promptchoice(first, \"Two\", 12); ex_promptchoice(first, \"Three\", 13); \
         centerprint(first, \"hidden\");",
        "void() PlayerPostThink = { if (self.impulse) { print(\"chose \", ftos(self.impulse), \
         \"\\n\"); self.impulse = 0; } };",
        &[],
    );
    let has = |sent: &[u8], text: &str| {
        let text = text.as_bytes();
        sent.windows(text.len()).any(|window| window == text)
    };
    let [shown, _] = told.go();
    assert!(has(&shown, "\u{1a}Which?\n \n^a[[ One ]]^a\nTwo\0"));
    assert!(!has(&shown, "hidden"));
    let shown = pushes(&mut told, 0.0, 0.0);
    assert!(!has(&shown, "Which?"), "not each frame");
    let shown = pushes(&mut told, -200.0, 0.0);
    assert!(has(&shown, "Which?\nOne\n^a[[ Two ]]^a\nThree\0"));
    let shown = pushes(&mut told, -200.0, 0.0);
    assert!(!has(&shown, "Which?"), "the key is still down");
    pushes(&mut told, 0.0, 0.0);
    let shown = pushes(&mut told, -200.0, 0.0);
    assert!(has(&shown, "Which?\nTwo\n^a[[ Three ]]^a\n \0"));
    pushes(&mut told, 0.0, 0.0);
    let shown = pushes(&mut told, -200.0, 0.0);
    assert!(has(&shown, "^a[[ One ]]^a"), "round the end");
    let shown = pushes(&mut told, 200.0, 0.0);
    assert!(has(&shown, "^a[[ Three ]]^a"), "round the start");
    pushes(&mut told, 0.0, 200.0);
    pushes(&mut told, 0.0, 0.0);
    assert_eq!(told.printed(), "chose 13\n");
    assert_eq!(told.run.world.vector(1, "velocity")[0], 0.0);
}

// spec FTEBI-24.7: what may be lost is in the player's own datagram, if there is room
#[test]
fn a_message_that_may_be_lost_needs_room() {
    let reached = |bytes: usize| {
        let calls = format!(
            "msg_entity = second; for (float i = 0; i < {bytes}; i++) WriteByte(4, 7); \
             WriteString(4, \"a mark\"); multicast('0 0 0', 9);"
        );
        let options = LoadOptions {
            protocol: ProtocolVersion::NetQuake,
            ..LoadOptions::default()
        };
        who(&Told::with(&ledge(), &calls, "", &[], options).go(), MARK)
    };
    assert_eq!(reached(500), SECOND);
    assert_eq!(reached(1100), NONE);
}

// spec FTEBI-24.12: the builtins of QuakeTest's, to one player and to all
#[test]
fn quaketests_builtins_write() {
    let names = "void(entity e, float value) swritebyte = #0;\n\
                 void(entity e, string value) swritestring = #0;\n\
                 void(float value) bwritebyte = #0;\nvoid(string value) bwritestring = #0;\n";
    let mut told = Told::on(
        &ledge(),
        "swritebyte(second, 65); swritestring(second, \"a mark\"); \
         swritestring(world, \"to none\"); bwritebyte(66); bwritestring(\"to all\");",
        names,
        &[],
    );
    let sent = told.go();
    assert_eq!(who(&sent, b"Aa mark\0"), SECOND);
    assert_eq!(who(&sent, b"to none"), NONE);
    assert_eq!(who(&sent, b"Bto all\0"), ALL);
}

// spec FTEBI-24.1, FTEBI-25.10: a bot is sent nothing, and its commands are its own
#[test]
fn a_bot_is_sent_nothing() {
    let calls = "if (first.frags) return 1; first.frags = 1; entity bot = spawnclient(); \
                 msg_entity = bot; WriteString(1, \"a mark\"); \
                 sprint(bot, \"a mark\"); centerprint(bot, \"a mark\"); \
                 stuffcmd(bot, \"setinfo hat red\\n\"); bprint(\"to all\"); first.enemy = bot;";
    let more = "entity() spawnclient = #454;\nstring(entity e, string key) infokey = #80;\n\
                void() StartFrame = { entity e = nextent(world); if (e.enemy) { \
                e = e.enemy; print(\"<\", infokey(e, \"hat\"), \">\"); } };";
    let options = LoadOptions::default();
    let mut told = Told::with_slots(&ledge(), calls, more, &[], options, 3);
    let sent = told.go();
    assert_eq!(who(&sent, MARK), NONE);
    assert_eq!(who(&sent, b"to all"), ALL);
    told.run.frames(2, TIC).unwrap();
    let third = ClientId::new(2).unwrap();
    assert!(
        told.run
            .world
            .take_messages(third)
            .packets
            .concat()
            .is_empty()
    );
}

// spec FTEBI-23.2: a model that is named late is added to the list
#[test]
fn a_model_named_late_is_added() {
    let more = "void(entity e, string name) setmodel = #3;\n\
                float(string name) getmodelindex = #200;\n";
    let calls = "setmodel(first, \"progs/late.mdl\"); print(ftos(getmodelindex(\"progs/late.mdl\") \
                 == first.modelindex), \"\\n\");";
    let mut told = Told::on(&ledge(), calls, more, &[("developer", "1")]);
    let sent = told.go();
    let out = told.printed();
    assert!(
        out.contains("model progs/late.mdl not precached\n"),
        "{out}"
    );
    assert!(out.contains("\n1\n"), "{out}");
    assert_eq!(who(&sent, b"progs/late.mdl"), ALL);
}
