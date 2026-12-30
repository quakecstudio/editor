// SPDX-License-Identifier: GPL-3.0-or-later

//! What a client's program sees of the server's own entities, and the names of a map's places.

use std::rc::Rc;

use qc_edict::EdictNumber;
use qs_units::{Bounds, Vec3};

use super::{Client, DARKPLACES, Spec};
use crate::fteqw::client_program::{
    Access, ClothesColor, ClothesUse, Connection, Drawing, Effect, EnginesOwn, FrameChange, Length,
    ModelTrail, Packet, Player, ScenePart, SentEntity, SentPlayer, Shifted, SolidSize,
};

const DEFS: &str = "
.float drawmask, skin, effects, scale, fatness, alpha, colormap, frame, frame2, lerpfrac, frame1time;
.float baseframe, basebone, baselerpfrac, tag_index, movetype;
.vector colormod, glowmod, velocity;
.float number;
void(string model, float(float isnew) fn, float flags) deltalisten = #371;
__variant(float number, float field) getentity = #504;
__variant(float p, float n, float type) getplayerstat = #0;
string(vector where) getlocationname = #0;
void(optional float seat) clearscene = #300;
void(float mask) addentities = #301;
void() renderscene = #304;
float(float isnew) quiet = { print(sprintf(\"%g%s \", self.entnum, isnew ? \"+\" : \"\")); return 0; };
float(float isnew) mine = { quiet(isnew); return 1; };
void() CSQC_Ent_Remove = { print(sprintf(\"-%g \", self.entnum)); remove(self); };
";

/// `EF_ROTATE` of a model's file, and where the file has it.
const TURNS: u8 = 8;
const FLAGS_AT: usize = 76;
const MODELS: &[&str] = &[
    "",
    "maps/test.bsp",
    "*1",
    "progs/turns.mdl",
    "progs/plain.mdl",
];

fn spec(source: &str) -> Spec<'_> {
    let model = include_bytes!("../../../../../../docs/spec/vectors/fte-server/models/quake.mdl");
    let (mut turning, mut plain) = (model.to_vec(), model.to_vec());
    turning[FLAGS_AT] |= TURNS;
    plain[FLAGS_AT] &= !TURNS;
    let mut spec = Spec {
        source,
        models: MODELS,
        files: vec![("progs/turns.mdl", turning), ("progs/plain.mdl", plain)],
        ..Spec::default()
    };
    spec.frame.entities_at = 2.5;
    spec.frame.entity_room = 40;
    spec
}

fn entity(number: usize, model: u16) -> SentEntity {
    SentEntity {
        entity: EdictNumber::new(number),
        model,
        ..SentEntity::default()
    }
}

fn started(before: &str, start: &str, change: impl FnOnce(&mut Spec<'_>)) -> Client {
    let source = format!(
        "{DEFS}{before}
void(float api, string engine, float version) CSQC_Init = {{ {start} }};
void(float w, float h) CSQC_UpdateView = {{ clearscene(); addentities(1); renderscene(); }};"
    );
    let mut spec = spec(&source);
    change(&mut spec);
    let mut client = spec.start();
    client.program.take_asked();
    client
}

/// Shows a view with `entities`: what the program prints, and which of them the engine is not to
/// draw.
fn shown(client: &mut Client, entities: &[SentEntity]) -> (String, Vec<usize>) {
    client.frame.entities = Some(entities.into());
    view(client)
}

fn view(client: &mut Client) -> (String, Vec<usize>) {
    assert!(
        client
            .with(|program, progs, lent| program.draw_view(progs, lent))
            .unwrap()
    );
    let drawings = client.program.take_asked().drawings;
    let scenes = drawings.iter().filter_map(|drawing| match drawing {
        Drawing::Scene(scene) => Some(&scene.parts),
        _ => None,
    });
    let without = scenes.flatten().filter_map(|part| match part {
        ScenePart::Engines(EnginesOwn::Entities { without }) => Some(without),
        _ => None,
    });
    let without = without.flatten().map(|entity| entity.index()).collect();
    (client.printed(), without)
}

// spec CSM-29.1: a program listens for a model by its name, and `*` is for every model
// spec CSM-29.2: the program is told of each entity in turn, and may draw it itself
#[test]
fn a_program_listens_for_models() {
    let sent = [entity(3, 3), entity(5, 4), entity(9, 0)];
    let mut client = started(
        "",
        "deltalisten(\"progs/plain.mdl\", mine, 0); deltalisten(\"progs/none.mdl\", mine, 0);",
        |_| {},
    );
    assert_eq!(client.printed(), "");
    assert_eq!(shown(&mut client, &sent), ("5+ ".to_owned(), vec![5]));

    // The last call counts.
    let mut client = started(
        "",
        "deltalisten(\"progs/plain.mdl\", mine, 0); deltalisten(\"*\", quiet, 0);
         deltalisten(\"progs/turns.mdl\", mine, 0);",
        |_| {},
    );
    assert_eq!(shown(&mut client, &sent), ("3+ 5+ 9+ ".to_owned(), vec![3]));
}

// spec CSM-29.1: what is no function is refused, and so is a program that may not see the game
#[test]
fn a_listener_is_a_function() {
    let mut client = started("", "deltalisten(\"*\", (float(float))99999i, 0);", |_| {});
    assert_eq!(client.printed(), "PF_DeltaListen: Bad function index\n");
    let mut client = started(
        "void(vector size, float scores) CSQC_DrawHud = {};",
        "deltalisten(\"*\", mine, 0); print(vtos(getentity(1, 1)));",
        |spec| spec.access = Access::HudOnly,
    );
    let printed = client.printed();
    assert!(
        printed.contains("PF_DeltaListen: game access is blocked"),
        "{printed}"
    );
    assert!(printed.contains("0.0"), "{printed}");
}

// spec CSM-29.3: the program's entity stays until the server no longer sends the entity, or gives
// it a model without a listener
#[test]
fn a_followed_entity_stays_while_it_is_sent() {
    let mut client = started("", "deltalisten(\"progs/plain.mdl\", quiet, 0);", |_| {});
    let mut say = |sent: &[SentEntity]| shown(&mut client, sent).0;
    assert_eq!(say(&[entity(3, 4), entity(5, 4)]), "3+ 5+ ");
    assert_eq!(say(&[entity(3, 4), entity(4, 4), entity(5, 4)]), "3 4+ 5 ");
    // Stale ones go before the next of a higher number is told of.
    assert_eq!(say(&[entity(3, 3), entity(4, 3), entity(5, 4)]), "-3 -4 5 ");
    assert_eq!(say(&[]), "-5 ");
    assert_eq!(say(&[entity(5, 4)]), "5+ ");
}

// spec CSM-29.3: a new entity is drawn with the engine's, but in a program for DarkPlaces
#[test]
fn a_followed_entity_is_drawn_with_the_engines() {
    let before = "float(float isnew) told = { print(sprintf(\"%g \", self.drawmask)); return 0; };";
    let masks = |crc| {
        let mut client = started(before, "deltalisten(\"*\", told, 0);", |spec| {
            spec.crc = crc;
            spec.frame.sent_players = Rc::new([Some(SentPlayer {
                model: 4,
                ..SentPlayer::default()
            })]);
        });
        shown(&mut client, &[entity(5, 4)]).0
    };
    assert_eq!(masks(None), "1 1 ");
    assert_eq!(masks(Some(DARKPLACES)), "1 0 ");
}

/// An entity that is on its way from one place and one frame to another.
fn moving(number: usize, model: u16) -> SentEntity {
    SentEntity {
        frame: 7,
        effects: 8,
        origin: Vec3::new(9.0, 0.0, 0.0),
        skin: 2,
        colormap: 0x5a,
        scale: 32,
        fatness: -8,
        draw_flags: 3,
        own_light: 40,
        tint: [32, 16, 64],
        glow: [16, 32, 32],
        opacity: 127,
        tag: 6,
        movetype: 4,
        velocity: [80, -8, 4],
        shifted: Shifted {
            origin: Vec3::new(1.0, 2.0, 3.0),
            angles: [10.0, 20.0, 30.0],
            next_origin: Vec3::new(8.0, 0.0, 0.0),
            next_angles: [11.0, 21.0, 31.0],
            frame: FrameChange {
                frame: 7,
                since: 2.75,
                before: 6,
                before_since: 2.0,
                lasts: 1.0,
            },
            base: FrameChange {
                frame: 4,
                ..FrameChange::default()
            },
            base_bone: 5,
        },
        ..entity(number, model)
    }
}

const FIELDS: &str = "
float(float isnew) all = {
    print(sprintf(\"%v / %v / %g %g %g %g %g\\n\", self.origin, self.angles, self.frame, self.frame1time, self.frame2, self.lerpfrac, self.baseframe));
    print(sprintf(\"%g %g / %g %g %g %g %g\\n\", self.basebone, self.baselerpfrac, self.modelindex, self.effects, self.skin, self.scale, self.fatness));
    print(sprintf(\"%v / %v / %g %g %g %v\\n\", self.colormod, self.glowmod, self.alpha, self.tag_index, self.movetype, self.velocity));
    print(sprintf(\"%g %v %v\\n\", self.solid, self.mins, self.maxs));
    return 0;
};";

// spec CSM-29.4: the program's entity has what the server sent, as the engine shows it now
#[test]
fn a_followed_entity_has_what_the_server_sent() {
    let mut client = started(FIELDS, "deltalisten(\"*\", all, 0);", |_| {});
    let sent = SentEntity {
        solid: SolidSize::new(0x8020_1810),
        ..moving(5, 4)
    };
    assert_eq!(
        shown(&mut client, &[sent]).0,
        "1 2 3 / 10 20 30 / 7 0.25 6 0.75 4\n5 0 / 4 8 2 2 -0.5\n\
         1 0.5 2 / 0.5 1 1 / 0.5 6 4 10 -1 0.5\n2 -16 -16 -24 16 16 32\n"
    );
    // One that does not say how clear it is, and is as solid as its model: the model of the map.
    let sent = SentEntity {
        opacity: 255,
        solid: SolidSize::MODEL,
        ..moving(5, 1)
    };
    let (printed, _) = shown(&mut client, &[sent]);
    let lines: Vec<_> = printed.lines().collect();
    assert_eq!(lines[2], "1 0.5 2 / 0.5 1 1 / 0 6 4 10 -1 0.5");
    assert!(lines[3].starts_with("4 "), "{printed}");
    assert_ne!(lines[3], "4 0 0 0 0 0 0");
}

// spec CSM-29.4: the flags leave the place, the turning and the trail to the program
#[test]
fn a_listeners_flags_leave_more_to_the_program() {
    let source = "float(float isnew) turned = { print(sprintf(\"%v %v\\n\", self.origin, self.angles)); return 0; };";
    let turned = |flags: u32| {
        let start = format!("deltalisten(\"*\", turned, {flags});");
        let mut client = started(source, &start, |_| {});
        let sent = moving(5, 3);
        let first = shown(&mut client, &[sent]).0;
        client.frame.entities = Some(Rc::new([sent]));
        assert!(
            client
                .with(|program, progs, lent| program.draw_view(progs, lent))
                .unwrap()
        );
        assert_eq!(client.printed(), first);
        (first, client.program.take_asked().effects)
    };
    let trail = |start| {
        vec![Effect::ModelTrail(ModelTrail {
            model: "progs/turns.mdl".to_owned(),
            start,
            end: Vec3::new(9.0, 0.0, 0.0),
            seconds: 0.05,
            entity: EdictNumber::new(5),
        })]
    };
    let (shifted, latest) = (Vec3::new(1.0, 2.0, 3.0), Vec3::new(8.0, 0.0, 0.0));
    assert_eq!(turned(0), ("1 2 3 0 250 0\n".to_owned(), trail(shifted)));
    assert_eq!(turned(1), ("8 0 0 0 250 0\n".to_owned(), trail(latest)));
    assert_eq!(turned(6), ("1 2 3 10 20 30\n".to_owned(), Vec::new()));
}

fn player() -> SentPlayer {
    SentPlayer {
        model: 4,
        weapon_model: 3,
        skin: 1,
        effects: 4,
        opacity: 127,
        size: Bounds::new(Vec3::new(-16.0, -16.0, -24.0), Vec3::new(16.0, 16.0, 32.0)),
        origin: Vec3::new(50.0, 0.0, 0.0),
        view_angles: [20.0, 90.0, 0.0],
        velocity: Vec3::new(100.0, 0.0, 0.0),
        gravity: Vec3::new(0.0, 0.0, -1.0),
        shifted: moving(1, 4).shifted,
        ..SentPlayer::default()
    }
}

fn with_player(spec: &mut Spec<'_>) {
    spec.frame.sent_players = Rc::new([None, Some(player())]);
    spec.frame.players[1] = Player {
        shirt: ClothesColor::Row(4),
        trousers: ClothesColor::Row(12),
        ..Player::default()
    };
}

// spec CSM-29.5: a player's entity has its latest place, and a third of its look up or down
// spec CSM-29.2: the players come first
#[test]
fn a_program_follows_the_players() {
    let source = "float(float isnew) all = {
        print(sprintf(\"%g%s %g %g / %v / \", self.entnum, isnew ? \"+\" : \"\", self.colormap, self.modelindex, self.origin));
        print(sprintf(\"%.2f %g / %g %g %g %g\\n\", self.angles_x, self.angles_y, self.velocity_x, self.frame, self.scale, self.alpha));
        return 1; };";
    let start = "deltalisten(\"progs/plain.mdl\", all, 0);";
    let mut client = started(source, start, with_player);
    let told = "2+ 2 4 / 50 0 0 / -6.66 90 / 100 7 1 0.5\n";
    let other = "7+ 90 4 / 1 2 3 / 10.00 20 / 10 7 2 0.5\n";
    assert_eq!(
        shown(&mut client, &[moving(7, 4)]),
        (format!("{told}{other}"), vec![2, 7])
    );
    client.frame.sent_players = Rc::new([None, None]);
    let (printed, without) = shown(&mut client, &[moving(7, 4)]);
    assert!(printed.starts_with("-2 7 "), "{printed}");
    assert_eq!(without, [7]);
}

fn asked(body: &str, change: impl FnOnce(&mut Spec<'_>)) -> String {
    let source = format!("{DEFS}void(string s) GameCommand = {{ {body} }};");
    let mut spec = spec(&source);
    change(&mut spec);
    spec.start().command()
}

const ASKS: &str = "
float(float field) of = { return getentity(5, field); };
vector(float field) place = { return getentity(5, field); };
void(float a, float b, float c, float d, float e) five = { print(sprintf(\"%g %g %g %g %g\\n\", of(a), of(b), of(c), of(d), of(e))); };
void(float a, float b, float c, float d) four = { print(sprintf(\"%v / %v / %v / %v\\n\", place(a), place(b), place(c), place(d))); };
";

// spec CSM-29.6: `getentity` tells of an entity of the last message
#[test]
fn a_program_asks_about_the_servers_entities() {
    let source = format!(
        "{DEFS}{ASKS}void(string s) GameCommand = {{
        five(-1, 0, 5, 7, 9); five(10, 11, 16, 200, 201); five(202, 203, 205, 206, 207);
        five(209, 210, 211, 212, 214); five(215, 216, 218, 0, 0);
        four(1, 204, 8, 208); four(12, 13, 14, 15);
        vector falls = place(217);
        print(sprintf(\"%v %.2f\\n\", place(213), falls_z));
        print(sprintf(\"%g %v\\n\", getentity(6, 0), (vector)place(17)));
    }};"
    );
    let mut spec = spec(&source);
    spec.frame.entities = Some(Rc::new([SentEntity {
        second_model: 9,
        clothes: ClothesUse::Rows,
        glow_size: 11,
        glow_color: 12,
        light: [1024, 512, 0, 300],
        light_style: 13,
        light_flags: 14,
        tag_entity: 15,
        trail_effect: 16,
        solid: SolidSize::new(0x8020_1810),
        ..moving(5, 4)
    }]));
    assert_eq!(
        spec.start().command(),
        "40 1 2 0.498039 10\n5 2 0 4 9\n8 7 -8 3 40\n11 12 13 14 300\n15 6 16 1 1\n\
         1 2 3 / 10 20 30 / 4 2 8 / 2 4 4\n\
         -16 -16 -24 / 16 16 32 / -15 -14 -21 / 17 18 35\n\
         1 0.5 0 -1.00\n\
         PF_getentity: field 17 is not supported\n0 0 0 0\n"
    );
}

// spec CSM-29.6: which way an entity falls: down, unless the server sends another way
#[test]
fn an_entity_falls_its_own_way() {
    let falls = |gravity| {
        let body = "vector way = getentity(5, 217); print(sprintf(\"%.2f %.2f %.2f\", fabs(way_x), way_y, way_z + 0.001));";
        let source =
            format!("{DEFS}float(float v) fabs = #43;\nvoid(string s) GameCommand = {{ {body} }};");
        let mut spec = spec(&source);
        spec.frame.entities = Some(Rc::new([SentEntity {
            gravity,
            ..entity(5, 4)
        }]));
        spec.start().command()
    };
    assert_eq!(falls([0, 0]), "0.00 0.00 -1.00");
    // Level, a quarter to the left.
    assert_eq!(falls([64, 64]), "0.00 1.00 0.00");
}

// spec CSM-29.6: the directions of a model that is not of the map have the pitch the other way
#[test]
fn a_program_asks_which_way_an_entity_looks() {
    let ask = |model| {
        let body = "vector at = getentity(5, 6); print(sprintf(\"%v %.2f %.2f\", at, v_forward_z, v_up_z));
            at = getentity(5, 2); print(sprintf(\" %.2f\", at_z)); at = getentity(5, 3); print(sprintf(\" %.2f\", at_y));
            at = getentity(5, 4); print(sprintf(\" %.2f\", at_z));";
        asked(body, |spec| {
            let mut sent = moving(5, model);
            sent.shifted.angles = [30.0, 0.0, 0.0];
            spec.frame.entities = Some(Rc::new([sent]));
        })
    };
    assert_eq!(ask(4), "1 2 3 0.50 0.87 0.50 -1.00 0.87");
    assert_eq!(ask(1), "1 2 3 -0.50 0.87 -0.50 -1.00 0.87");
}

// spec CSM-29.6: a colour of clothes is the one of the player that `colormap` counts to
#[test]
fn an_entity_wears_a_players_clothes() {
    let clothes = asked(
        "print(sprintf(\"%g %g\", getentity(5, 9), getentity(5, 10)));",
        |spec| {
            with_player(spec);
            spec.frame.entities = Some(Rc::new([SentEntity {
                colormap: 1,
                ..entity(5, 4)
            }]));
        },
    );
    assert_eq!(clothes, "12 4");
}

// spec CSM-29.6: an entity that the server did not send is 0 in everything, which only
// `developer` tells
#[test]
fn a_program_asks_about_an_entity_that_is_not_there() {
    let body = "print(sprintf(\"%g %v\", getentity(5, 0), (vector)getentity(5, 1)));
        print(sprintf(\" %g\\n\", getentity(-1, 1)));";
    assert_eq!(asked(body, |_| {}), "0 0 0 0 0\n");
    let told = asked(body, |spec| spec.settings = &[("developer", "1")]);
    assert!(
        told.contains("PF_getentity: entity 5 is not valid\n")
            && told.contains("PF_getentity: entity -1 is not valid\n"),
        "{told}"
    );
}

// spec CSM-29.7: a player is told of as the player that it is
#[test]
fn a_program_asks_about_a_sent_player() {
    let source = format!(
        "{DEFS}{ASKS}void(string s) GameCommand = {{
        print(sprintf(\"%g %g %g %g %g %g \", getentity(2, 0), getentity(2, 9), getentity(2, 10), getentity(2, 11), getentity(2, 200), getentity(2, 201)));
        print(sprintf(\"%g %g %g %g %g\\n\", getentity(2, 5), getentity(2, 7), getentity(2, 202), getentity(2, 206), getentity(2, 214)));
        vector a = getentity(2, 1), b = getentity(2, 208), c = getentity(2, 217), d = getentity(2, 14), e = getentity(2, 17);
        print(sprintf(\"%v / %v / %v / %v / %v\\n\", a, b, c, d, e));
        a = getentity(2, 8); print(sprintf(\"%v\\n\", a));
    }};"
    );
    let mut spec = spec(&source);
    with_player(&mut spec);
    // The player is told of also where the other entities have its number.
    spec.frame.entities = Some(Rc::new([entity(2, 3)]));
    assert_eq!(
        spec.start().command(),
        "1 12 4 1 4 3 0.0625 0.498039 4 96 0\n\
         1 2 3 / 1 1 1 / 0 0 -1 / -15 -14 -21 / 0 0 0\n4 4 4\n"
    );
}

// spec CSM-29.3: an entity that the server sends with a function of its own is not told of
// spec CSM-29.10: a stat names the program's entity, whichever way the program has it
#[test]
fn a_stat_names_the_programs_entity() {
    const READS: &str = "
float() readbyte = #360;
void(float isnew) CSQC_Ent_Update = { self.number = readbyte(); };
float(float isnew) kept = { self.number = self.entnum + 100; return 0; };
void(string s) GameCommand = {
    entity e = getplayerstat(1, 4, 4); print(sprintf(\"%g \", e.number));
    e = getplayerstat(1, 5, 4); print(sprintf(\"%g \", e.number));
    e = getplayerstat(1, 6, 4); print(sprintf(\"%g \", e.number));
    e = getplayerstat(1, 7, 4); print(sprintf(\"%d\", e == world));
};";
    let mut client = started(READS, "deltalisten(\"*\", kept, 0);", |spec| {
        with_player(spec);
        let stats = &mut spec.frame.players[1].stats;
        for (stat, entity) in [(4, 5), (5, 6), (6, 2), (7, 30)] {
            stats.set_whole(stat, entity);
        }
    });
    let sent = [entity(5, 4), entity(6, 4)];
    shown(&mut client, &sent);
    assert_eq!(client.command(), "105 106 102 1");
    let (done, _) = client.read(&[6, 0, 33, 0, 0], Packet::Entities(Length::Unknown));
    assert!(done.unwrap());
    assert_eq!(shown(&mut client, &sent).0, "-6 ");
    assert_eq!(client.command(), "105 33 102 1");
}

const PLACES: &[u8] = b"// the places of a map\r\n\
0 0 0 start of the map\r\n\
800 0 0 $loc_name_ra ${loc_name_quad}room\n\
x 0 0 nowhere\n\
8 8 8\n\
200, 64,8,100,8,64, \"the \"box\n\
500,0,0,600,9,9,in the open\n\
-800 0 0 a name that is longer than any name of a place may be\n";

// spec CSM-29.8: a place has the name of the box or the point that is the nearest
// spec CSM-29.9: a `$` in a name stands for a setting's value
#[test]
fn a_place_has_a_name() {
    let body = "print(getlocationname('1 2 3'), \"|\", getlocationname('90 0 0'), \"|\", getlocationname('150 5 0'));
        print(\"|\", getlocationname('550 1 1'), \"|\", getlocationname('-100 0 0'));";
    let with = |change: fn(&mut Spec<'_>)| {
        asked(body, |spec| {
            spec.files.push(("locs/test.loc", PLACES.to_vec()));
            change(spec);
        })
    };
    assert_eq!(
        with(|_| {}),
        "start of the map|ra quadroom|the |in the open|a name that is longer than any name of a place "
    );
    let nowhere = "someplace|someplace|someplace|someplace|someplace";
    assert_eq!(
        with(|spec| spec.settings = &[("tp_loadlocs", "0")]),
        nowhere
    );
    assert_eq!(with(|spec| spec.frame.players.truncate(1)), nowhere);
    assert_eq!(
        with(|spec| spec.frame.connection = Connection::Connecting),
        nowhere
    );
}

// spec CSM-29.9: how a name is written after a `$`
#[test]
fn a_name_is_expanded() {
    let named = |name: &str| {
        let file = format!("0,0,0,1,1,1,{name}\n").into_bytes();
        asked("print(getlocationname('0 0 0'));", |spec| {
            spec.files.push(("locs/test.loc", file));
            spec.settings = &[("loc_name_ra", "a \"b\""), ("loc_name_rl", "rocket")];
        })
    };
    for (name, expanded) in [
        ("5$$ $loc_name_rlx y", "5$ rocketx y"),
        ("$nothing at ${nothing}all", "$nothing at ${nothing}all"),
        (
            "a \"$loc_name_rl\" $loc_name_rl",
            "a \"$loc_name_rl\" rocket",
        ),
        ("${loc_name_ra}s", "a \"b\"s"),
        ("${loc_name_ra asis}", "a \"b\""),
        (
            "${loc_name_rl q}${nothing ?}${nothing !}",
            "rocket${nothing !}",
        ),
        ("${-nothing ?}  end", "end"),
        ("${nothing ?}  end", "  end"),
        ("$-loc_name_rl", "rocketl"),
        ("${$loc_name_rl}", "${$loc_name_rl}"),
    ] {
        assert_eq!(named(name), expanded, "{name}");
    }
}
