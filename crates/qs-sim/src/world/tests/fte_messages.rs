// SPDX-License-Identifier: GPL-3.0-or-later

//! What the clients of a program under FTE are told: its texts (FTEBI-25), names added to the lists
//! (FTEBI-23, FTEBI-30) and light styles (FTEBI-32). The boxes of models are here too (FTEBI-31).

use qc_builtins::engine_state::Precache;
use qc_progs::{Engine, Game, GameProfile, Progs, ReadOptions};

use super::hexen2::{hexen2_ledge, hexen2_with, two_vertex_model};
use super::{
    P, PLAYER_SIZE, Running, compile_for_fteqw, entity, ledge, quake_on, running_from, sprite_file,
};
use crate::fixtures::MapSpec;
use crate::protocol::ProtocolVersion;
use crate::world::quakeworld::tests::{
    REPLY_FRAMES, checked_models, connect, first, frames, quake_world_progs_with, second,
    settled_with, sign_on,
};
use crate::{ClientId, LoadOptions, MaxPlayers, SaveGame, Skill, UserCmd, World};

pub(crate) const TIC: f64 = 0.05;

/// What the programs call. The harness has some builtins already, with one text each; `all_`,
/// `one_`, `centre_` and `stuff_` are the same with more.
const CALLS: &str = "string(string s, ...) strcat = #0;\nvoid(string s, ...) print = #0;\nstring(float n) ftos = #0;\n\
    string(vector v) vtos = #0;\nentity(entity e) nextent = #0;\n\
    void(string s, ...) all_ = #23;\nvoid(entity e, string s, ...) one_ = #24;\n\
    void(entity e, string s, ...) centre_ = #73;\nvoid(entity e, string s, ...) stuff_ = #21;\n\
    void(entity e, float flags, string s, ...) stuffcmdflags = #0;\n\
    float(entity e) isbackbuffered = #0;\nvoid(string s, ...) conprint = #0;\n\
    void(entity e, string s, ...) ex_sprint = #0;\nvoid(string s, ...) ex_bprint = #0;\n\
    void(entity e, string s, ...) ex_centerprint = #0;\n\
    void(entity e, string s, float choices) ex_prompt = #0;\n\
    void(entity e, string s, float impulse) ex_promptchoice = #0;\n\
    void(entity e) ex_clearprompt = #0;\n\
    void(float style, string text, vector color) colored_ = #35;\n\
    void(float style, float value) lightstylestatic = #0;\n\
    float(float style) lightstylevalue = #0;\n\
    string(float style, optional __out vector color) getlightstyle = #0;\n\
    vector(float style) getlightstylergb = #0;\nvector(vector place) getlight = #0;\n\
    float(string name, optional float query) getmodelindex = #0;\n\
    float(string name, optional float query) getsoundindex = #0;\n\
    string(float n) modelnameforindex = #0;\nstring(float n) soundnameforindex = #0;\n\
    float(string name) precache_vwep_model = #0;\n\
    float(string name) particleeffectnum = #0;\n";

/// A game of two players whose program does `calls` when it is told to ([`Told::go`]).
#[derive(Clone, Default)]
pub(crate) struct Setup<'a> {
    pub(crate) calls: &'a str,
    /// The rest of the program.
    pub(crate) more: &'a str,
    pub(crate) settings: &'a [(&'a str, &'a str)],
    pub(crate) files: Vec<(String, Vec<u8>)>,
    pub(crate) map: Option<MapSpec>,
    /// Slots that no player is in.
    pub(crate) empty_slots: i32,
    pub(crate) protocol: ProtocolVersion,
}

pub(crate) struct Told {
    pub(crate) run: Running,
}

impl Setup<'_> {
    fn options(&self) -> LoadOptions {
        LoadOptions {
            profile: quake_on(Engine::Fteqw),
            settings: self
                .settings
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect(),
            maxplayers: MaxPlayers::new(2 + self.empty_slots),
            protocol: self.protocol,
            ..LoadOptions::default()
        }
    }

    /// The level before its players.
    pub(crate) fn loaded(self) -> Told {
        let source = format!(
            "{CALLS}entity first, second;\n{}\n\
             void() PutClientInServer = {{ self.health = 100; self.solid = 3; self.movetype = 3; \
             self.view_ofs = '0 0 22'; {PLAYER_SIZE} }};\n\
             void() calls = {{ {} }};\n\
             void() StartFrame = {{ first = nextent(world); \
             second = nextent(first); if (!first.ammo_cells) return; first.ammo_cells = 0; \
             calls(); }};\n",
            self.more, self.calls
        );
        let options = self.options();
        let map = self.map.unwrap_or_else(ledge);
        let run = running_from(&map, compile_for_fteqw(&source), "", self.files, options);
        Told { run }
    }

    /// The level with its players in it, who have read all that they were told as they came in.
    pub(crate) fn played(self) -> Told {
        let mut told = self.loaded();
        told.enter();
        told.sent();
        told.printed();
        told
    }

    /// What each player is sent for the calls.
    pub(crate) fn sent(self) -> [Vec<u8>; 2] {
        self.played().go()
    }

    pub(crate) fn printed(self) -> String {
        let mut told = self.played();
        told.go();
        told.printed()
    }
}

/// The game of a program that does `calls`.
pub(crate) fn calling(calls: &str) -> Setup<'_> {
    Setup {
        calls,
        ..Setup::default()
    }
}

impl Told {
    pub(crate) fn enter(&mut self) {
        self.run.connect();
        self.run.connect();
        self.run.frames(2, TIC).unwrap();
    }

    /// Has the program do its calls, and gives what each player was sent for them.
    pub(crate) fn go(&mut self) -> [Vec<u8>; 2] {
        self.run.world.set_float_field(P, "ammo_cells", 1.0);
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

    /// What the first player is sent for a move ahead and to the side.
    pub(crate) fn push(&mut self, forward: f32, side: f32) -> Vec<u8> {
        let cmd = UserCmd {
            forward,
            side,
            ..UserCmd::default()
        };
        self.run.world.set_command(ClientId::FIRST, cmd);
        self.run.frames(1, TIC).unwrap();
        let [first, _] = self.sent();
        first
    }
}

pub(crate) fn holds(sent: &[u8], bytes: &[u8]) -> bool {
    sent.windows(bytes.len()).any(|window| window == bytes)
}

/// Which of the two players was sent `bytes`.
pub(crate) fn who(sent: &[Vec<u8>; 2], bytes: &[u8]) -> [bool; 2] {
    sent.each_ref().map(|sent| holds(sent, bytes))
}

pub(crate) const ALL: [bool; 2] = [true; 2];
pub(crate) const NONE: [bool; 2] = [false; 2];
pub(crate) const FIRST: [bool; 2] = [true, false];
pub(crate) const SECOND: [bool; 2] = [false, true];
/// A text that no other message has.
const MARK: &[u8] = b"a mark\0";

// spec FTEBI-25.1: a print to all, which each player's own console prints, and one to a player
// spec FTEBI-25.3: an entity that is no player is told nothing
#[test]
fn a_program_prints_to_its_players() {
    let mut told = calling("all_(\"to \", \"all\");").played();
    assert_eq!(who(&told.go(), b"\x08to all\0"), ALL);
    assert_eq!(told.printed(), "", "the server's own console");
    let mut told = calling("one_(second, \"to \", \"one\");").played();
    assert_eq!(who(&told.go(), b"\x08to one\0"), SECOND);
    assert_eq!(told.printed(), "");
    let mut told = calling("one_(world, \"a mark\"); centre_(world, \"a mark\");").played();
    assert_eq!(who(&told.go(), MARK), NONE);
    assert_eq!(
        told.printed(),
        "tried to sprint to a non-client\ntried to centerprint to a non-client\n"
    );
}

// spec FTEBI-25.2: a player that enters is not told what everyone is told of it
#[test]
fn a_player_is_not_told_that_it_enters() {
    let setup = Setup {
        more: "void() ClientConnect = { all_(\"a mark\"); };",
        ..Setup::default()
    };
    let mut told = setup.loaded();
    told.enter();
    assert_eq!(who(&told.sent(), MARK), FIRST, "of the second alone");
}

// spec FTEBI-25.5: of the centre prints of a frame, the last is shown
#[test]
fn the_last_centre_print_of_a_frame_is_shown() {
    let sent = calling("centre_(second, \"early\"); centre_(second, \"a \", \"mark\");").sent();
    assert_eq!(who(&sent, b"\x1aa mark\0"), SECOND);
    assert_eq!(who(&sent, b"early"), NONE);
}

// spec FTEBI-25.5: a centre print for a player that comes in waits until it plays
#[test]
fn a_centre_print_waits_for_the_player() {
    let setup = Setup {
        more: "void() ClientConnect = { centre_(self, \"a mark\"); };",
        ..Setup::default()
    };
    let mut told = setup.loaded();
    told.enter();
    assert_eq!(who(&told.sent(), b"\x1aa mark\0"), ALL);
}

// spec FTEBI-25.6: the flags say who runs a command
#[test]
fn a_command_is_for_whom_its_flags_say() {
    let reached = |flags: i32| {
        let calls = format!("stuffcmdflags(first, {flags}, \"a \", \"mark\");");
        who(&calling(&calls).sent(), b"\x09a mark\0")
    };
    for (flags, players) in [
        (0, FIRST),
        (1, FIRST),
        (2, NONE),
        (4, ALL),
        (6, NONE),
        (8, FIRST),
        (12, ALL),
    ] {
        assert_eq!(reached(flags), players, "{flags}");
    }
    let sent = calling("stuff_(first, \"disconnect\\n\"); stuff_(first, \"a \", \"mark\");").sent();
    assert_eq!(who(&sent, b"disconnect"), NONE);
    assert_eq!(who(&sent, b"\x09a mark\0"), FIRST);
}

// spec FTEBI-25.13: what a player is sent while it comes in reaches it
// spec FTEBI-25.6: with 8 a command may be lost, as it is for a player that is not in yet
#[test]
fn a_command_may_be_lost() {
    let setup = Setup {
        more: "void() ClientConnect = { stuffcmdflags(self, 8, \"is lost\"); \
               stuffcmdflags(self, 0, \"a mark\"); };",
        ..Setup::default()
    };
    let mut told = setup.loaded();
    told.enter();
    let sent = told.sent();
    assert_eq!(who(&sent, b"is lost"), NONE);
    assert_eq!(who(&sent, MARK), ALL);
}

// spec FTEBI-25.7: a player of ours reads all that it is sent, and the world is none
#[test]
fn a_player_has_nothing_that_waits() {
    let calls = "print(ftos(isbackbuffered(first)), \"\\n\"); isbackbuffered(world);";
    assert_eq!(
        calling(calls).printed(),
        "0\nPF_isbackbuffered: Not a client\n"
    );
}

// spec FTEBI-25.8: the prints of the re-release have a format
// spec FTEBI-25.9: `conprint` is for the console alone
#[test]
fn a_print_with_a_format() {
    let sent = calling("ex_sprint(second, \"{1} {0}\", \"mark\", \"a\");").sent();
    assert_eq!(who(&sent, b"\x08a mark\0"), SECOND);
    let sent = calling("ex_bprint(\"{} {}\", \"a\", \"mark\");").sent();
    assert_eq!(who(&sent, b"\x08a mark\0"), ALL);
    let sent = calling("ex_centerprint(first, \"a {}\", \"mark\");").sent();
    assert_eq!(who(&sent, b"\x1aa mark\0"), FIRST);
    let mut told = calling("conprint(\"a \", \"mark\");").played();
    assert_eq!(who(&told.go(), b"a mark"), NONE);
    assert_eq!(told.printed(), "a mark");
}

const WHICH: &str = "ex_prompt(first, \"Which?\", 3); ex_promptchoice(first, \"One\", 11); \
    ex_promptchoice(first, \"Two\", 12); ex_promptchoice(first, \"Three\", 13); \
    centre_(first, \"hidden\");";

// spec FTEBI-25.11: a player is shown the question, the answer that it is at and those beside it
// spec FTEBI-25.12: its moves choose
#[test]
fn a_player_answers_with_its_moves() {
    let setup = Setup {
        calls: WHICH,
        more: "void() PlayerPostThink = { if (self.impulse) { print(\"chose \", \
               ftos(self.impulse), \"\\n\"); self.impulse = 0; } };",
        ..Setup::default()
    };
    let mut told = setup.played();
    let [shown, _] = told.go();
    assert!(holds(&shown, b"\x1aWhich?\n \n^a[[ One ]]^a\nTwo\0"));
    assert!(!holds(&shown, b"hidden"));
    let shown = told.push(0.0, 0.0);
    assert!(!holds(&shown, b"Which?"), "not each frame");
    let shown = told.push(-200.0, 0.0);
    assert!(holds(&shown, b"Which?\nOne\n^a[[ Two ]]^a\nThree\0"));
    let shown = told.push(-200.0, 0.0);
    assert!(!holds(&shown, b"Which?"), "the key is still down");
    told.push(0.0, 0.0);
    let shown = told.push(-200.0, 0.0);
    assert!(holds(&shown, b"Which?\nTwo\n^a[[ Three ]]^a\n \0"));
    told.push(0.0, 0.0);
    let shown = told.push(-200.0, 0.0);
    assert!(holds(&shown, b"^a[[ One ]]^a"), "round the end");
    let shown = told.push(200.0, 0.0);
    assert!(holds(&shown, b"^a[[ Three ]]^a"), "round the start");
    told.push(0.0, 200.0);
    told.push(0.0, 0.0);
    assert_eq!(told.printed(), "chose 13\n");
    assert_eq!(told.run.world.vector(P, "velocity")[0], 0.0);
}

// spec FTEBI-25.12: a move of just 100 is a key, and one that stays down counts once
#[test]
fn a_slow_move_answers_too() {
    let setup = Setup {
        calls: WHICH,
        more: "void() PlayerPostThink = { if (self.impulse) { print(\"chose \", \
               ftos(self.impulse), \"\\n\"); self.impulse = 0; } };",
        ..Setup::default()
    };
    let mut told = setup.played();
    told.go();
    assert!(holds(&told.push(-100.0, 0.0), b"^a[[ Two ]]^a"));
    assert!(!holds(&told.push(-100.0, 0.0), b"Which?"));
    assert!(holds(&told.push(100.0, 0.0), b"^a[[ One ]]^a"));
    assert!(!holds(&told.push(100.0, 0.0), b"Which?"));
    told.push(0.0, 100.0);
    told.push(0.0, 100.0);
    told.push(0.0, 0.0);
    assert_eq!(told.printed(), "chose 11\n");
}

// spec FTEBI-25.11: the question is shown again each second, until it is taken away
#[test]
fn a_question_stays_until_it_is_taken_away() {
    let setup = Setup {
        calls: "if (first.frags) ex_clearprompt(first); else ex_prompt(first, \"Which?\", 0); \
                first.frags = 1;",
        ..Setup::default()
    };
    let mut told = setup.played();
    assert_eq!(who(&told.go(), b"\x1aWhich?\0"), FIRST);
    told.run.frames(30, TIC).unwrap();
    assert_eq!(who(&told.sent(), b"\x1aWhich?\0"), FIRST, "a second later");
    assert_eq!(who(&told.go(), b"\x1a\0"), FIRST, "the screen is cleared");
    told.run.frames(30, TIC).unwrap();
    assert_eq!(who(&told.sent(), b"Which?"), NONE);
}

// spec FTEBI-25.10: a bot is sent nothing
#[test]
fn a_bot_is_sent_nothing() {
    let setup = Setup {
        calls: "entity bot = nextent(second); one_(bot, \"a mark\"); centre_(bot, \"a mark\"); \
                stuff_(bot, \"a mark\"); all_(\"to all\"); \
                stuffcmdflags(first, 4, \"for all\"); particleeffectnum(\"late.smoke\");",
        empty_slots: 1,
        ..Setup::default()
    };
    let mut told = setup.played();
    let progs = Progs::read_with(&told.run.progs, ReadOptions::UNCHECKED).unwrap();
    let bot = told.run.world.add_bot(&progs, Skill::Normal, None);
    let bot = bot.unwrap().unwrap();
    told.run.frames(2, TIC).unwrap();
    told.sent();
    let sent = told.go();
    assert_eq!(who(&sent, MARK), NONE);
    assert_eq!(who(&sent, b"to all"), ALL);
    assert!(told.run.world.is_spawned(bot));
    let packets = told.run.world.take_messages(bot).packets;
    assert!(packets.concat().is_empty());
}

// spec FTEBI-23.2: a model that a field names late is added to the list, and a developer reads of it
// spec FTEBI-31.4: one that `setmodel` names is too, and the console warns of it
#[test]
fn a_model_named_late_is_added() {
    let calls = "setmodel(second, \"progs/late.mdl\"); \
        print(ftos(getmodelindex(\"progs/late.mdl\", 1) == second.modelindex), \"\\n\");";
    let warning = "WARNING: SV_ModelIndex: model progs/late.mdl not precached\n";
    let mut told = calling(calls).played();
    assert_eq!(who(&told.go(), b"\x4d\x03\0progs/late.mdl\0"), ALL);
    assert_eq!(told.printed(), format!("{warning}1\n"));

    let held = |settings| {
        let mut told = Setup {
            calls: "first.weaponmodel = \"progs/late.mdl\";",
            settings,
            ..Setup::default()
        }
        .played();
        told.go();
        told.run.frames(1, TIC).unwrap();
        told.printed()
    };
    assert_eq!(held(&[]), "");
    assert_eq!(held(&[("developer", "1")]), warning);
}

// spec FTEBI-30.2: a sound is added once, and its name given back or its number
// spec FTEBI-30.3: a model is added once; the clients are told of a name that is added late
#[test]
fn a_late_name_is_told() {
    let mut told = Setup {
        calls: "print(precache_sound(\"misc/late.wav\"), precache_sound(\"misc/late.wav\"), \
                precache_model(\"progs/late.mdl\"), \"\\n\");",
        settings: &[("developer", "1")],
        ..Setup::default()
    }
    .played();
    let sent = told.go();
    assert_eq!(who(&sent, b"\x4d\x01\x80misc/late.wav\0"), ALL);
    assert_eq!(who(&sent, b"\x4d\x03\0progs/late.mdl\0"), ALL);
    let twice = sent[0].windows(4).filter(|part| part == b"late").count();
    assert_eq!(twice, 2, "each once");
    assert_eq!(
        told.printed(),
        "Delayed sound precache: misc/late.wav\nDelayed model precache: progs/late.mdl\n\
         misc/late.wavmisc/late.wavprogs/late.mdl\n"
    );
    let hack = Setup {
        calls: "float n = (__variant)precache_sound(\"misc/late.wav\"); print(ftos(n));",
        settings: &[("dpcompat_precachesoundhack", "1")],
        ..Setup::default()
    };
    assert_eq!(hack.printed(), "1");
}

// spec FTEBI-30.2: a bad name ends the program's run
#[test]
fn a_bad_name_is_refused() {
    let mut told = calling("precache_sound(\" bad\");").played();
    told.run.world.set_float_field(P, "ammo_cells", 1.0);
    let ended = format!("{:?}", told.run.frames(1, TIC).unwrap_err());
    assert!(ended.contains("PF_precache_sound: Bad string"), "{ended}");
}

// spec FTEBI-30.1: what the program names while the level starts is in the lists, and told to nobody
#[test]
fn a_name_of_the_levels_start_is_not_told() {
    let mut told = Setup {
        more: "void() worldspawn = { precache_sound(\"misc/early.wav\"); };",
        ..Setup::default()
    }
    .loaded();
    told.enter();
    let sent = told.sent();
    assert_eq!(who(&sent, b"misc/early.wav\0"), ALL, "in the list");
    assert_eq!(who(&sent, b"\x4d\x01\x80"), NONE);
}

// spec FTEBI-30.4: the numbers of names, which are added unless the program says not to
// spec FTEBI-30.5: the names of numbers
#[test]
fn names_and_numbers() {
    let calls = "print(ftos(getmodelindex(\"progs/new.mdl\", 1)), \
        ftos(getmodelindex(\"progs/new.mdl\")), ftos(getmodelindex(\"progs/new.mdl\", 1)), \"\\n\"); \
        print(ftos(getsoundindex(\"new.wav\", 1)), ftos(getsoundindex(\"new.wav\")), \
        ftos(getsoundindex(\"new.wav\", 1)), \"\\n\"); \
        print(modelnameforindex(3), \" \", soundnameforindex(1), \"\\n\"); \
        print(ftos(modelnameforindex(0) == __NULL__), ftos(modelnameforindex(99) == __NULL__), \
        ftos(soundnameforindex(-1) == __NULL__));";
    assert_eq!(
        calling(calls).printed(),
        "033\n011\nprogs/new.mdl new.wav\n111"
    );
}

// spec FTEBI-30.6: the models of weapons, which a program names as the level starts
#[test]
fn a_model_of_a_weapon_in_hand() {
    let setup = Setup {
        calls: "print(ftos(precache_vwep_model(\"progs/b.mdl\")), \"\\n\"); \
                precache_vwep_model(\"progs/c.mdl\"); precache_vwep_model(\"a;b\");",
        more: "void() worldspawn = { precache_vwep_model(\"progs/a.mdl\"); \
               precache_vwep_model(\"progs/b.mdl\"); };",
        ..Setup::default()
    };
    assert_eq!(
        setup.printed(),
        "1\nPF_precache_vwep_model: not spawn-time\nPF_precache_vwep_model: bad string\n"
    );
}

// spec FTEBI-30.7: an effect has a number from 1, and the clients are told of it
// spec FTEBI-30.8: DarkPlaces' effects are added first when the program names one of its file
#[test]
fn an_effect_has_a_number() {
    let calls = "print(ftos(particleeffectnum(\"late.smoke\")), \
        ftos(particleeffectnum(\"late.fire\")), ftos(particleeffectnum(\"late.smoke\")), \
        ftos(particleeffectnum(\"\")));";
    let mut told = calling(calls).played();
    let sent = told.go();
    assert_eq!(who(&sent, b"\x4d\x01\x40late.smoke\0"), ALL);
    assert_eq!(who(&sent, b"\x4d\x02\x40late.fire\0"), ALL);
    assert_eq!(told.printed(), "1210");

    let file = b"// effects\neffect smoke\ncount 1\neffect TE_GUNSHOT\neffect fire\n".to_vec();
    let of_darkplaces = |settings, name: &str| {
        let text = Setup {
            calls: &format!("print(ftos(particleeffectnum(\"{name}\")));"),
            settings,
            files: vec![("effectinfo.txt".to_owned(), file.clone())],
            ..Setup::default()
        }
        .printed();
        text.parse::<f32>().unwrap()
    };
    assert!(of_darkplaces(&[], "effectinfo.fire") > 30.0);
    assert!(of_darkplaces(&[("sv_listen_dp", "1")], "late.fire") > 30.0);
    assert_eq!(of_darkplaces(&[], "late.fire"), 1.0);
}

// spec FTEBI-32.2: a style in id's message, and in FTE's when it has a colour or a high number
#[test]
fn a_light_style_is_told_with_its_color() {
    for (call, message) in [
        ("lightstyle(3, \"abc\");", b"\x0c\x03abc\0".as_slice()),
        ("colored_(3, \"abc\", '1 1 1');", b"\x0c\x03abc\0"),
        ("colored_(3, \"abc\", '1 0 1');", b"\x39\x03\x05abc\0"),
        (
            "colored_(3, \"abc\", '1 0.5 0');",
            b"\x39\x03\x87\0\x04\0\x02\0\0abc\0",
        ),
        ("lightstyle(255, \"abc\");", b"\x0c\xffabc\0"),
        ("lightstyle(300, \"abc\");", b"\x39\x2c\x47\x01abc\0"),
        ("lightstylestatic(3, 40);", b"\x0c\x03y\0"),
    ] {
        assert_eq!(who(&calling(call).sent(), message), ALL, "{call}");
    }
}

// spec FTEBI-32.2: a client that comes in is told of each style that is set
#[test]
fn a_player_that_comes_in_is_told_of_the_styles() {
    let mut told = Setup {
        more: "void() worldspawn = { colored_(2, \"m\", '1 0 0'); lightstyle(300, \"abc\"); };",
        ..Setup::default()
    }
    .loaded();
    told.enter();
    let sent = told.sent();
    assert_eq!(who(&sent, b"\x39\x02\x01m\0\x0c\x03\0"), ALL);
    assert_eq!(who(&sent, b"\x39\x2c\x47\x01abc\0"), ALL);
    assert_eq!(who(&sent, b"\x39\x40"), NONE, "one that is not set");
}

// spec FTEBI-32.1: which styles there are, and what the console says of a bad one
// spec FTEBI-32.3, FTEBI-32.5: a style's text, colour and first letter
// spec FTEBI-32.6: a style of one letter
// spec FTEBI-32.7: the light of a place
#[test]
fn a_program_reads_its_styles() {
    for (calls, text) in [
        (
            "lightstyle(65536, \"a\");",
            "WARNING: Bad lightstyle 65536.\n",
        ),
        ("lightstyle(-1, \"a\");", "WARNING: Bad lightstyle -1.\n"),
        (
            "lightstyle(65535, \"c\"); print(getlightstyle(65535));",
            "c",
        ),
        (
            "colored_(5, \"cz\", '1 0 0.5'); vector c; print(getlightstyle(5, c)); \
             print(ftos(c_x * 100 + c_y * 10 + c_z), \" \", ftos(lightstylevalue(5)));",
            "cz100.5 2",
        ),
        (
            "print(ftos(getlightstyle(40) == __NULL__), ftos(lightstylevalue(40)));",
            "10",
        ),
        (
            "lightstylestatic(5, -3); print(getlightstyle(5)); lightstylestatic(5, 3); \
             print(getlightstyle(5)); lightstylestatic(5, 25); print(getlightstyle(5));",
            "ady",
        ),
        ("print(ftos(getlight('1 2 3') == '128 128 128'));", "1"),
    ] {
        assert_eq!(calling(calls).printed(), text, "{calls}");
    }
    let long = format!("lightstyle(1, \"{}\");", "m".repeat(64));
    let said = calling(&long).printed();
    assert!(said.contains("Style string is longer"), "{said}");
}

// spec FTEBI-32.4: how bright a style is now
#[test]
fn a_style_is_as_bright_as_its_letter() {
    for (style, bright) in [
        ("colored_(5, \"i\", '1 0 0.5');", "1 0 0.5' * (8 / 256)"),
        ("lightstyle(5, \"=0.5\");", "1 1 1' * 0.5"),
        ("colored_(5, \"\", '1 1 0');", "1 1 0' * (264 / 256)"),
    ] {
        let calls = format!("{style} print(ftos(getlightstylergb(5) == '{bright}));");
        assert_eq!(calling(&calls).printed(), "1", "{style}");
    }
}

// spec FTEBI-32.4: a style's text has ten letters a second
#[test]
fn a_style_goes_through_its_letters() {
    let calls = "vector light; lightstyle(5, \"abcdefghijklmnopqrstuvwxyz\"); \
                 light = getlightstylergb(5); print(ftos(light_x * 256), \" \", ftos(time), \";\");";
    let mut told = calling(calls).played();
    for _ in 0..3 {
        told.go();
        told.run.frames(13, TIC).unwrap();
    }
    for shown in told.printed().split_terminator(';') {
        let (letter, time) = shown.split_once(' ').unwrap();
        let (letter, time): (f32, f32) = (letter.parse().unwrap(), time.parse().unwrap());
        // The server's own clock is a double, so the letter may change a frame earlier or later.
        assert!((letter - time * 10.0).abs() <= 1.0, "{shown}");
    }
}

/// An IQM model and a Half-Life model, and another file.
fn models_with((name, bytes): (&str, Vec<u8>)) -> Vec<(String, Vec<u8>)> {
    let solid = include_bytes!("../../../../../docs/spec/vectors/fte-server/models/solid.iqm");
    let life = include_bytes!("../../../../../docs/spec/vectors/fte-server/models/life.mdl");
    vec![
        ("models/solid.iqm".to_owned(), solid.to_vec()),
        ("models/life.mdl".to_owned(), life.to_vec()),
        (name.to_owned(), bytes),
    ]
}

// spec FTEBI-31.5: the box of each kind of model
#[test]
fn a_model_has_a_box() {
    let box_of = |model: &str, settings| {
        let map = MapSpec {
            submodels: vec![([-1.0, -2.0, -3.0], [4.0, 5.0, 6.0])],
            ..ledge()
        };
        let calls = format!(
            "entity e = spawn(); setsize(e, '1 1 1', '2 2 2'); setmodel(e, \"{model}\"); \
             print(vtos(e.mins), vtos(e.maxs), vtos(e.size));"
        );
        let text = Setup {
            calls: &calls,
            more: "void() worldspawn = { precache_model(\"progs/a.spr\"); \
                   precache_model(\"maps/none.bsp\"); precache_model(\"models/solid.iqm\"); \
                   precache_model(\"models/life.mdl\"); };",
            settings,
            files: models_with(("progs/a.spr", sprite_file(32, 64))),
            map: Some(map),
            ..Setup::default()
        }
        .printed();
        let numbers = text.replace('\'', " ");
        let numbers = numbers.split_whitespace();
        numbers
            .filter_map(|number| number.parse().ok())
            .collect::<Vec<f32>>()
    };
    let kept = [1.0, 1.0, 1.0, 2.0, 2.0, 2.0, 1.0, 1.0, 1.0];
    let plain = [-16.0, -16.0, -16.0, 16.0, 16.0, 16.0, 32.0, 32.0, 32.0];
    assert_eq!(box_of("progs/a.spr", &[]), plain);
    let own = [-1.0, -2.0, -3.0, 4.0, 5.0, 6.0, 5.0, 7.0, 9.0];
    assert_eq!(box_of("*1", &[]), own);
    assert_eq!(box_of("maps/none.bsp", &[]), kept);
    let real = [("sv_gameplayfix_setmodelrealbox", "1")];
    assert_eq!(box_of("models/solid.iqm", &[]), plain);
    let own = [0.0, 0.0, 0.0, 8.0, 8.0, 16.0, 8.0, 8.0, 16.0];
    assert_eq!(box_of("models/solid.iqm", &real), own);
    // FTE has no box of a Half-Life model's own.
    assert_eq!(box_of("models/life.mdl", &real), [0.0; 9]);
    let sprite = [-16.0, -16.0, -32.0, 16.0, 16.0, 32.0, 32.0, 32.0, 64.0];
    assert_eq!(box_of("progs/a.spr", &real), sprite);
}

// spec FTEBI-25.1: QuakeWorld's prints have a level, which a client may be above
// spec FTEBI-25.4: a spectator is told what the player that it follows is told
#[test]
fn a_spectator_is_told_what_its_player_is_told() {
    let bytes = quake_world_progs_with(
        "",
        "void(entity e, float level, string s) sprint = #24;\n\
         void(entity e, string s) centerprint = #73;\nvoid(entity e, string s) stuffcmd = #21;\n\
         entity(entity e) nextent = #47;\n\
         void() StartFrame = { local entity e; e = nextent(world); \
         if (!e.frags) return; e.frags = 0; sprint(e, 1, \"low\"); sprint(e, 2, \"high\"); \
         centerprint(e, \"centre\"); stuffcmd(e, \"command\"); };",
    );
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let heard = |settings: &[(&str, &str)], userinfo: &str| {
        let options = LoadOptions {
            profile: GameProfile::new(Game::QuakeWorld, Engine::Fteqw).unwrap(),
            settings: settings
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect(),
            ..LoadOptions::default()
        };
        let mut world = settled_with(&progs, 2, checked_models(), options);
        let (player, spectator) = (first(), second());
        sign_on(&mut world, &progs, player, "\\name\\a\\msg\\2");
        let userinfo = format!("\\name\\s\\spectator\\1{userinfo}");
        sign_on(&mut world, &progs, spectator, &userinfo);
        world.client_command(spectator, "ptrack 0");
        world.frame(&progs, TIC).unwrap();
        for id in [player, spectator] {
            drop(world.take_messages(id));
        }
        world.set_float_field(P, "frags", 1.0);
        frames(&mut world, &progs, REPLY_FRAMES);
        [player, spectator].map(|id| {
            let sent = world.take_messages(id).packets.concat();
            ["low", "high", "centre", "command"]
                .into_iter()
                .filter(|text| holds(&sent, text.as_bytes()))
                .collect::<Vec<_>>()
        })
    };
    let [player, spectator] = heard(&[], "");
    assert_eq!(player, ["high", "centre", "command"]);
    assert_eq!(spectator, ["low", "high", "centre"]);
    let [_, spectator] = heard(&[("sv_specprint", "4")], "");
    assert_eq!(spectator, ["command"]);
    let [_, spectator] = heard(&[("sv_specprint", "7")], "\\sp\\1");
    assert_eq!(spectator, ["centre"]);
}

// spec FTEBI-25.5: a centre print waits while the client's other messages wait for room
// spec FTEBI-25.7: the program is told that they do
#[test]
fn a_centre_print_waits_for_room() {
    let bytes = quake_world_progs_with(
        "",
        "void(entity e, float level, string s) sprint = #24;\n\
         void(entity e, string s) centerprint = #73;\nentity(entity e) nextent = #47;\n\
         float(entity e) isbackbuffered = #234;\n\
         void() StartFrame = { local entity e; e = nextent(world); \
         if (!e.frags) return; e.frags = 0; centerprint(e, \"centre\"); \
         if (isbackbuffered(e)) sprint(e, 2, \"too early\"); \
         while (!isbackbuffered(e)) { \
         sprint(e, 2, \"a text that is long enough to fill a message when it is sent often\"); } \
         sprint(e, 2, \"it waits\"); };",
    );
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let options = LoadOptions {
        profile: GameProfile::new(Game::QuakeWorld, Engine::Fteqw).unwrap(),
        ..LoadOptions::default()
    };
    let mut world = settled_with(&progs, 1, checked_models(), options);
    sign_on(&mut world, &progs, first(), "\\name\\a");
    frames(&mut world, &progs, REPLY_FRAMES);
    drop(world.take_messages(first()));
    world.set_float_field(P, "frags", 1.0);
    frames(&mut world, &progs, 4 * REPLY_FRAMES);
    let sent = world.take_messages(first()).packets.concat();
    let at = |text: &[u8]| sent.windows(text.len()).position(|part| part == text);
    assert_eq!(at(b"too early"), None);
    assert!(at(b"it waits").unwrap() < at(b"centre").unwrap());
}

// spec FTEBI-25.2: a player that enters is not told what `ClientConnect` prints, but what comes after
// spec FTEBI-25.5: a centre print waits until the player is in the game
#[test]
fn a_player_of_quakeworld_enters() {
    let bytes = quake_world_progs_with(
        "",
        "void(float level, string s) bprint = #23;\nvoid(entity e, string s) centerprint = #73;\n\
         entity(entity e) nextent = #47;\n\
         void() ClientConnect = { bprint(2, \"connects\"); };\n\
         void() StartFrame = { centerprint(nextent(nextent(world)), \"centre\"); };\n\
         void() PutClientInServer = { bprint(2, \"is put in\"); };\n",
    );
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let options = LoadOptions {
        profile: GameProfile::new(Game::QuakeWorld, Engine::Fteqw).unwrap(),
        ..LoadOptions::default()
    };
    let mut world = settled_with(&progs, 2, checked_models(), options);
    sign_on(&mut world, &progs, first(), "\\name\\a");
    drop(world.take_messages(first()));
    connect(&mut world, &progs, second(), "\\name\\b");
    frames(&mut world, &progs, REPLY_FRAMES);
    world.client_command(second(), "spawn 1 0");
    frames(&mut world, &progs, REPLY_FRAMES);
    let told = |world: &mut World, id: ClientId| {
        let sent = world.take_messages(id).packets.concat();
        ["connects", "is put in", "centre"].map(|text| holds(&sent, text.as_bytes()))
    };
    assert_eq!(told(&mut world, second()), [false; 3], "it is not in yet");
    world.client_command(second(), "begin 1");
    frames(&mut world, &progs, REPLY_FRAMES);
    assert_eq!(told(&mut world, first()), [true, true, false]);
    assert_eq!(told(&mut world, second()), [false, true, true]);
}

// spec FTEBI-31.5: Hexen II's boxes are 10 units wider than an alias model, and a sprite's are not
#[test]
fn hexen2s_boxes() {
    let source = "void() ticker = { precache_model(\"models/a.spr\"); \
        precache_model(\"models/a.mdl\"); precache_model(\"models/solid.iqm\"); \
        precache_model(\"models/life.mdl\"); setsize(self, '1 1 1', '2 2 2'); \
        setmodel(self, self.netname); };\n";
    let mut files = models_with(("models/a.spr", sprite_file(32, 64)));
    files.push(("models/a.mdl".to_owned(), two_vertex_model()));
    let box_of = |model: &str, real: &str| {
        let options = LoadOptions {
            profile: GameProfile::new(Game::Hexen2, Engine::Fteqw).unwrap(),
            settings: vec![("sv_gameplayfix_setmodelrealbox".to_owned(), real.to_owned())],
            ..LoadOptions::default()
        };
        let keys = format!("\"netname\" \"{model}\"\n");
        let entities = entity("ticker", "0 0 0", &keys);
        let run = hexen2_with(&hexen2_ledge(), source, &entities, files.clone(), options);
        let world = &run.world;
        let n = (1..run.num_edicts())
            .filter_map(|n| usize::try_from(n).ok())
            .find(|n| world.float(*n, "modelindex") != 0.0)
            .unwrap();
        (world.vector(n, "mins"), world.vector(n, "maxs"))
    };
    let (own_mins, own_maxs) = box_of("models/a.mdl", "1");
    let wider = (
        own_mins.map(|min| min - 10.0),
        own_maxs.map(|max| max + 10.0),
    );
    assert_eq!(box_of("models/a.mdl", "0"), wider);
    let sprite = ([-16.0, -16.0, -32.0], [16.0, 16.0, 32.0]);
    assert_eq!(box_of("models/a.spr", "0"), sprite);
    assert_eq!(box_of("models/none.mdl", "0"), ([1.0; 3], [2.0; 3]));
    let solid = ([-10.0, -10.0, -10.0], [18.0, 18.0, 26.0]);
    assert_eq!(box_of("models/solid.iqm", "0"), solid);
    let solid = ([0.0, 0.0, 0.0], [8.0, 8.0, 16.0]);
    assert_eq!(box_of("models/solid.iqm", "1"), solid);
    assert_eq!(box_of("models/life.mdl", "0"), ([0.0; 3], [0.0; 3]));
}

// spec FTEBI-30.3, FTEBI-31.4: the model of a piece of a puzzle is given by the piece's name alone
#[test]
fn a_piece_of_a_puzzle_has_a_model() {
    let source = "string(string s) precache_puzzle_model = #90;\n\
        void(entity e, string s) setpuzzlemodel = #87;\n\
        void() ticker = { precache_puzzle_model(\"gem\"); setpuzzlemodel(self, \"gem\"); };\n";
    let options = LoadOptions {
        profile: GameProfile::new(Game::Hexen2, Engine::Fteqw).unwrap(),
        ..LoadOptions::default()
    };
    let entities = entity("ticker", "0 0 0", "");
    let run = hexen2_with(&hexen2_ledge(), source, &entities, Vec::new(), options);
    let engine = run.world.server.builtins.engine();
    let number = engine.precache_index(Precache::Model, "models/puzzle/gem.mdl");
    let number = f32::from(u16::try_from(number.unwrap()).unwrap());
    let given = (1..run.num_edicts())
        .filter_map(|n| usize::try_from(n).ok())
        .filter(|n| run.world.float(*n, "modelindex").to_bits() == number.to_bits());
    assert_eq!(given.count(), 1);
    let out = String::from_utf8_lossy(&run.world.server.console_out);
    assert!(!out.contains("not precached"), "{out}");
}

// spec FTEBI-30.5: number 0 has the null string, which is not an empty name
#[test]
fn number_0_of_a_list_has_no_name() {
    let calls = "second.message = \"set\"; second.message = modelnameforindex(0); \
        second.target = modelnameforindex(1);";
    let mut told = calling(calls).played();
    told.go();
    assert_eq!(told.run.world.float(P + 1, "message").to_bits(), 0);
    assert_ne!(told.run.world.float(P + 1, "target").to_bits(), 0);
}

// spec FTEBI-31.4: an entity without a model has the null string
#[test]
fn an_entity_loses_its_model() {
    let calls = "setmodel(second, \"progs/player.mdl\"); setmodel(second, \"\");";
    let mut told = calling(calls).played();
    told.go();
    assert_eq!(told.run.world.float(P + 1, "model").to_bits(), 0);
    assert_eq!(told.run.world.float(P + 1, "modelindex"), 0.0);
}

// spec FTEBI-31.5: in a game of QuakeWorld's a model gives no size, unless a setting says so
#[test]
fn a_model_gives_no_size_in_quakeworld() {
    let bytes = quake_world_progs_with(
        "self.maxs = '1 2 3'; setmodel(self, \"progs/player.mdl\");",
        "void(entity e, string s) setmodel = #3;",
    );
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let maxs = |setting: &str| {
        let options = LoadOptions {
            profile: GameProfile::new(Game::QuakeWorld, Engine::Fteqw).unwrap(),
            settings: vec![(
                "sv_gameplayfix_setmodelsize_qw".to_owned(),
                setting.to_owned(),
            )],
            ..LoadOptions::default()
        };
        let world = settled_with(&progs, 1, checked_models(), options);
        world.vector(0, "maxs")
    };
    assert_eq!(maxs("0"), [1.0, 2.0, 3.0]);
    assert_eq!(maxs("1"), [16.0; 3]);
}

/// Names `count` of each thing that the clients are told of.
fn naming(count: i32) -> String {
    format!(
        "float i; for (i = 0; i < {count}; i++) {{ \
         precache_sound(strcat(\"sound/with/a/long/name/\", ftos(i), \".wav\")); \
         precache_model(strcat(\"model/with/a/long/name/\", ftos(i), \".mdl\")); \
         particleeffectnum(strcat(\"effect.with.a.long.name.\", ftos(i))); \
         lightstyle(100 + i, strcat(\"abcdefghijklmnopqrstuvwxyz\", ftos(i))); }}"
    )
}

/// The last of the things that [`naming`] names, as a client is told of them.
fn last_named(count: i32) -> [String; 4] {
    let last = count - 1;
    [
        format!("sound/with/a/long/name/{last}.wav\0"),
        format!("model/with/a/long/name/{last}.mdl\0"),
        format!("effect.with.a.long.name.{last}\0"),
        format!("abcdefghijklmnopqrstuvwxyz{last}\0"),
    ]
}

/// `MAX_MSGLEN` of id's Quake.
const LONGEST_PACKET: usize = 8000;

// spec FTEBI-30.11: what no message has room for is told over several frames, a thing once
#[test]
fn a_frame_names_more_than_a_message_has_room_for() {
    let calls = naming(300);
    let mut told = calling(&calls).played();
    told.run.world.set_float_field(P, "ammo_cells", 1.0);
    told.run.frames(20, TIC).unwrap();
    for n in [0, 1] {
        let packets = told
            .run
            .world
            .take_messages(ClientId::new(n).unwrap())
            .packets;
        assert!(packets.iter().all(|packet| packet.len() < LONGEST_PACKET));
        let sent = packets.concat();
        for name in last_named(300) {
            let times = sent
                .windows(name.len())
                .filter(|part| *part == name.as_bytes());
            assert_eq!(times.count(), 1, "{name}");
        }
    }
    told.run.frames(20, TIC).unwrap();
    assert_eq!(who(&told.sent(), b"/long/name/"), NONE, "and not again");
}

// spec FTEBI-30.11: a style that changes again before a client is told of it is told of as it is
#[test]
fn a_client_is_told_of_a_style_once() {
    let sent = calling("lightstyle(3, \"early\"); lightstyle(3, \"late\");").sent();
    assert_eq!(who(&sent, b"early"), NONE);
    assert_eq!(who(&sent, b"\x0c\x03late\0"), ALL);
}

// spec FTEBI-30.11: a client that comes in is told of every effect and style
#[test]
fn a_player_comes_in_to_many_names() {
    let more = format!("void() worldspawn = {{ {} }};", naming(300));
    let mut told = Setup {
        more: &more,
        ..Setup::default()
    }
    .loaded();
    told.enter();
    told.run.frames(20, TIC).unwrap();
    let sent = told.sent();
    for name in last_named(300) {
        assert_eq!(who(&sent, name.as_bytes()), ALL, "{name}");
    }
}

// spec FTEBI-30.11: a QuakeWorld client is told of them too, in its smaller messages
#[test]
fn a_quakeworld_player_comes_in_to_many_names() {
    let bytes = quake_world_progs_with(
        "local float i; local string n; i = 0; while (i < 300) { i = i + 1; n = ftos(i); \
         n = strcat(\"effect.with.a.long.name.\", n); particleeffectnum(n); n = ftos(i); \
         n = strcat(\"abcdefghijklmnopqrstuvwxyz\", n); lightstyle(100 + i, n); }",
        "string(float n) ftos = #26;\nstring(string a, string b) strcat = #115;\n\
         void(float style, string text) lightstyle = #35;\n\
         float(string name) particleeffectnum = #335;\n",
    );
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let options = LoadOptions {
        profile: GameProfile::new(Game::QuakeWorld, Engine::Fteqw).unwrap(),
        ..LoadOptions::default()
    };
    let mut world = settled_with(&progs, 1, checked_models(), options);
    sign_on(&mut world, &progs, first(), "\\name\\a");
    frames(&mut world, &progs, 20 * REPLY_FRAMES);
    let sent = world.take_messages(first()).packets.concat();
    let [_, _, effect, style] = last_named(301);
    assert!(holds(&sent, effect.as_bytes()));
    assert!(holds(&sent, style.as_bytes()));
}

// spec FTEBI-30.3: a player that comes in later has the late name in its list, and only there
#[test]
fn a_later_player_reads_a_late_name_once() {
    let mut told = calling("precache_sound(\"late.wav\");").loaded();
    told.run.connect();
    told.run.frames(2, TIC).unwrap();
    assert_eq!(who(&told.go(), b"late.wav"), FIRST);
    told.run.connect();
    told.run.frames(4, TIC).unwrap();
    let [_, second] = told.sent();
    let names = second.windows(8).filter(|window| window == b"late.wav");
    assert_eq!(names.count(), 1);
}

// spec FTEBI-2.2: FTE's lists are as long under any of Quake's protocols
#[test]
fn a_list_is_as_long_under_every_protocol() {
    for protocol in [ProtocolVersion::NetQuake, ProtocolVersion::FitzQuake] {
        let setup = Setup {
            calls: "float i; for (i = 0; i < 3000; i++) precache_sound(strcat(\"s\", ftos(i))); \
                    print(ftos(getsoundindex(\"s2999\", 1)));",
            protocol,
            ..Setup::default()
        };
        assert_eq!(setup.printed(), "3000", "{protocol:?}");
    }
}

/// What a program does to name things late, when `frags` of the world is set.
const NAMES_LATE: &str = "if (!world.frags) return; world.frags = 0; \
    setmodel(nextent(nextent(world)), \"progs/late.mdl\"); precache_sound(\"late.wav\"); \
    particleeffectnum(\"late.smoke\"); colored_(3, \"ab\", '1 0.5 0'); lightstyle(300, \"cd\");";

/// What is written of the names that [`NAMES_LATE`] adds.
const LATE_LINES: [&str; 3] = [
    "sv.particle_precache 1 \"late.smoke\"",
    "sv.lightstyles 3 \"ab\" 1 0.5 0",
    "sv.lightstyles 300 \"cd\" 1 1 1",
];

/// Whether `run` has each of the late names, and its second entity the late model.
fn has_late_names(run: &Running) -> bool {
    let lines = String::from_utf8(run.world.server.saved_lines()).unwrap();
    let engine = run.world.server.builtins.engine();
    let number = |kind, name: &str| {
        engine
            .precache_names(kind)
            .iter()
            .position(|own| own == name)
    };
    let model = number(Precache::Model, "progs/late.mdl");
    LATE_LINES.iter().all(|line| lines.contains(line))
        && number(Precache::Sound, "late.wav").is_some()
        && model.is_some_and(|number| {
            run.world.float(2, "modelindex").to_string() == number.to_string()
        })
}

// spec FTEBI-30.12: a saved game has the names and styles that the program set late
#[test]
fn a_saved_game_keeps_late_names() {
    let source = format!(
        "{CALLS}void() PutClientInServer = {{ self.health = 100; }};\n\
         void() thing = {{ }};\nvoid() StartFrame = {{ {NAMES_LATE} }};\n"
    );
    let bytes = compile_for_fteqw(&source);
    let progs = Progs::read_with(&bytes, ReadOptions::UNCHECKED).unwrap();
    let start = || {
        let options = LoadOptions {
            profile: quake_on(Engine::Fteqw),
            ..LoadOptions::default()
        };
        let things = entity("thing", "0 0 64", "");
        running_from(&ledge(), bytes.clone(), &things, Vec::new(), options)
    };
    let mut run = start();
    run.connect();
    run.frames(2, TIC).unwrap();
    run.world.set_float_field(0, "frags", 1.0);
    run.frames(1, TIC).unwrap();
    assert!(has_late_names(&run));
    let text = run.world.save_game(&progs).unwrap();
    let save = SaveGame::read(&text).unwrap();

    // The game that loads it has set a style of its own.
    let mut loaded = start();
    loaded
        .world
        .call(&progs)
        .restore_lines(b"sv.lightstyles 70 \"z\" 0 1 0\n");
    assert!(!has_late_names(&loaded));
    loaded.world.restore(&progs, &save).unwrap();
    assert!(has_late_names(&loaded));
    assert_eq!(loaded.world.light_style(70), None);
}

// spec FTEBI-30.12: a line is taken when its name is the next of its own list
#[test]
fn a_saved_line_is_the_next_of_its_list() {
    let mut told = calling("").played();
    let progs = told.run.progs.clone();
    let progs = Progs::read_with(&progs, ReadOptions::UNCHECKED).unwrap();
    let world = &mut told.run.world;
    let count = |world: &World, kind| world.server.builtins.engine().precache_names(kind).len();
    let [models, sounds] = [Precache::Model, Precache::Sound].map(|kind| count(world, kind));
    assert_ne!(models, sounds);
    let lines = format!(
        "sv.model_precache {sounds} \"progs/a.mdl\"\nsv.sound_precache {models} \"b.wav\"\n\
         sv.unknown {models} \"c\"\nsv.particle_precache 2 \"d\"\n\
         sv.lightstyles 65536 \"e\" 1 1 1\n"
    );
    let before = world.server.saved_lines();
    world.call(&progs).restore_lines(lines.as_bytes());
    assert_eq!(world.server.saved_lines(), before);
    for number in 1..1030 {
        let line = format!("sv.particle_precache {number} \"effect {number}\"\n");
        world.call(&progs).restore_lines(line.as_bytes());
    }
    let saved = String::from_utf8(world.server.saved_lines()).unwrap();
    assert_eq!(saved.matches("sv.particle_precache").count(), 1023);
}
