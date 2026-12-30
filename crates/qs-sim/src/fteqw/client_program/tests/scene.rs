// SPDX-License-Identifier: GPL-3.0-or-later

//! What a client's program has its client draw: views, entities, polygons and lights.

#![expect(
    clippy::panic,
    reason = "test code: anything else that is drawn is a failed test"
)]

use qc_edict::EdictNumber;
use qs_units::Vec3;

use super::{Client, DARKPLACES, HudFunction, Spec};
use crate::fteqw::client_program::{
    Access, ClothesColor, Decal, Drawing, DrawnAs, DrawnEntity, DynamicLight, Effect, EnginesOwn,
    Lens, Lighting, Listener, Mixing, Player, PolygonStyle, Polygons, Rect, Reverb, Scene,
    ScenePart, Scores, Seat, Shape, Sides, SkyRoom, TextureFilter, TextureSize, TextureSlot,
    TextureUse, Vertex, Visibility,
};
use crate::world::tests::sprite_file;
use qs_mdl::animated::{FrameState, Region};

const BUILTINS: &str = "
float player_localentnum;
.float skin, scale, alpha, renderflags, effects, colormap, forceshader, drawmask, fatness, frame;
.float drawflags, abslight, light_lev, pflags, style, flags, tag_index;
.vector colormod, glowmod, oldorigin, color;
.entity enemy, tag_entity;
.float() predraw;
.float camera_transform;
void(entity e, vector v) setorigin = #2;
void(entity e, string m) setmodel = #3;
void(entity e, vector mins, vector maxs) setsize = #4;
void() breakpoint = #6;
float(float yaw, float dist, optional float settrace) walkmove = #32;
void(entity e) makestatic = #69;
vector(entity e, float tag) rotatevectorsbytag = #234;
float(string name, optional string text, ...) shaderforname = #238;
void(optional float seat) clearscene = #300;
void(float mask) addentities = #301;
void(entity e) addentity = #302;
void(entity e, vector dir, vector average, vector range) addentity_lighting = #0;
void(entity e) removeentity = #0;
float(float property, ...) setproperty = #303;
void() renderscene = #304;
float(vector org, float radius, vector rgb, optional float style, optional string cube, optional float pflags) dynamiclight_add = #305;
float(vector org, float radius, vector rgb, optional float style, optional string cube, optional float pflags) dynamiclight_spawnstatic = #0;
__variant(float light, float field) dynamiclight_get = #372;
void(float light, float field, __variant value) dynamiclight_set = #373;
void(string texture, optional float flags, optional float is2d) R_BeginPolygon = #306;
void(vector org, vector st, vector rgb, float alpha) R_PolygonVertex = #307;
void() R_EndPolygon = #308;
void(float radius, vector st) R_EndPolygonRibbon = #0;
void(string shader, int flags, void *verts, int *indexes, int count) addtrisoup_simple = #0;
vector(float property) getproperty = #309;
vector(vector v) unproject = #310;
vector(vector v) project = #311;
void(vector org, vector f, vector r, vector u, optional float reverb, optional vector vel) SetListener = #351;
void(string name, optional string desc) registercommand = #352;
void(string shader, vector org, vector up, vector side, vector rgb, float alpha) adddecal = #375;
void*(int size) memalloc = #0;
void(float slot, void *props, int size) setup_reverb = #0;
entity(entity start, .string field, string match) search = #18;
";
const MODEL: &str = "progs/s.spr";

fn source_of(before: &str, body: &str) -> String {
    format!(
        "{BUILTINS}
entity() thing = {{ entity e = spawn(); setmodel(e, \"{MODEL}\"); return e; }};
{before}
void(float w, float h) CSQC_UpdateView = {{ {body} }};"
    )
}

/// A client whose program does `body` for each view, with a player that stands at an eye.
fn viewing(source: &str, spec: Spec<'_>) -> Client {
    let mut spec = Spec {
        source,
        files: vec![(MODEL, sprite_file(20, 40))],
        ..spec
    };
    spec.frame.seats = vec![Seat {
        view_entity: 9,
        origin: Vec3::new(0.0, 0.0, -10.0),
        eye: Vec3::new(1.0, 2.0, 12.0),
        eye_angles: [10.0, 20.0, 0.0],
        view_angles: [5.0, 6.0, 7.0],
        ..Seat::default()
    }];
    let mut client = spec.start();
    client.printed();
    client.program.take_asked();
    client
}

/// Draws a view: what the program has drawn, and what it prints.
fn drawn(client: &mut Client) -> (Vec<Drawing>, String) {
    let is_drawn = client.with(|program, progs, lent| program.draw_view(progs, lent));
    assert!(is_drawn.unwrap());
    (client.program.take_asked().drawings, client.printed())
}

fn view_of(body: &str, spec: Spec<'_>) -> (Vec<Drawing>, String) {
    drawn(&mut viewing(&source_of("", body), spec))
}

fn printed(body: &str) -> String {
    view_of(body, Spec::default()).1
}

/// The only scene that `body` draws.
fn scene_with(before: &str, body: &str, spec: Spec<'_>) -> Scene {
    let (drawings, _) = drawn(&mut viewing(&source_of(before, body), spec));
    let mut scenes = drawings.into_iter().filter_map(|drawing| match drawing {
        Drawing::Scene(scene) => Some(*scene),
        Drawing::Polygons(_) | Drawing::Texture(_) => None,
    });
    let scene = scenes.next().unwrap();
    assert!(scenes.next().is_none());
    scene
}

fn scene(body: &str) -> Scene {
    scene_with(
        "",
        &format!("clearscene(); {body} renderscene();"),
        Spec::default(),
    )
}

/// The program's own entities in a scene.
fn own(scene: &Scene) -> Vec<&DrawnEntity> {
    let parts = scene.parts.iter();
    parts
        .filter_map(|part| match part {
            ScenePart::Own(drawn) => Some(&**drawn),
            ScenePart::Engines(_) | ScenePart::Without(_) | ScenePart::SeenBy(_) => None,
        })
        .collect()
}

fn skins(scene: &Scene) -> Vec<i32> {
    own(scene).iter().map(|drawn| drawn.skin).collect()
}

/// The error that ends the run of `body`.
fn failure(body: &str) -> String {
    let source = source_of("", body);
    let mut client = viewing(&source, Spec::default());
    let ended = client.with(|program, progs, lent| program.draw_view(progs, lent));
    let error = ended.unwrap_err();
    format!("{error:?}{}", client.printed())
}

// spec CSM-17.1: `clearscene` takes everything out of the scene
// spec CSM-17.2: the view is then of the whole screen from the player's own eyes, a little off
#[test]
fn a_cleared_view_is_the_players_own() {
    let body = "
    clearscene();
    addentity(thing());
    setproperty(20, 1);
    setproperty(11, '9 9 9');
    setproperty(1, '5 5 0');
    clearscene();
    print(sprintf(\"%v|%v|%v|%v\\n\", getproperty(1), getproperty(4), getproperty(11), getproperty(15)));
    print(sprintf(\"%v|%v|%v|%v|%v\\n\", getproperty(19), getproperty(20), getproperty(21), getproperty(203), getproperty(200)));
    renderscene();";
    let spec = Spec {
        settings: &[("fov", "100"), ("gl_mindist", "9"), ("gl_maxdist", "4096")],
        ..Spec::default()
    };
    let (drawings, said) = view_of(body, spec);
    assert_eq!(
        said,
        "0 0 0|320 240 0|1.0625 2.0625 12.0625|10 20 0\n1 0 0|0 0 0|0 0 0|100 0 0|1 0 0\n"
    );
    let [Drawing::Scene(scene)] = drawings.as_slice() else {
        panic!("{drawings:?}");
    };
    assert!(scene.parts.is_empty());
    let view = &scene.view;
    assert_eq!((view.seat, view.lens), (Some(0), Lens::Perspective));
    // `gl_mindist` counts up to 4.
    assert_eq!([view.nearest, view.farthest], [4.0, 4096.0]);
}

// spec CSM-17.3: a property gives what it is set to, a vector's parts one at a time
// spec CSM-17.4: `setproperty` gives 1 for a property that there is, and 0 for another
#[test]
fn a_property_gives_what_it_is_set_to() {
    let vectors = [(1, 2), (4, 2), (8, 2), (11, 3), (15, 3), (33, 3)];
    for (whole, parts) in vectors {
        for part in 1..=parts {
            let number = whole + part;
            let body = format!(
                "print(ftos(setproperty({whole}, '10 20 30')));
                 print(sprintf(\" %v\", getproperty({number})));
                 setproperty({number}, 5); print(sprintf(\" %v\", getproperty({number})));"
            );
            assert_eq!(printed(&body), format!("1 {part}0 0 0 5 0 0"), "{number}");
        }
    }
    for number in [19, 20, 21, 23, 24, 200, 203] {
        let body = format!(
            "setproperty({number}, 1); print(sprintf(\"%v\", getproperty({number})));
             setproperty({number}, 0); print(sprintf(\" %v\", getproperty({number})));"
        );
        assert_eq!(printed(&body), "1 0 0 0 0 0", "{number}");
    }
    let body = "setproperty(7, '1 2 0', '30 40 0');
        print(sprintf(\"%v|%v|%v\", getproperty(1), getproperty(4), getproperty(7)));
        setproperty(224, '0.25 0.5 9'); print(sprintf(\"|%v\", getproperty(224)));
        setproperty(225, '1 2 3', '4 5 6'); print(sprintf(\"|%v\", getproperty(225)));";
    assert_eq!(printed(body), "1 2 0|30 40 0|30 40 0|0.25 0.5 0|1 2 3");
    let body = "print(sprintf(\"%v|%v|%v\", getproperty(204), getproperty(205), getproperty(223)));
        print(sprintf(\" %g %g %g\", setproperty(204, '1 1 0'), setproperty(99, 1), setproperty(222, '1 2 3')));";
    assert_eq!(printed(body), "320 240 0|640 480 0|96 96 1 0 0 1");
}

// spec CSM-17.3: a developer is told of a number that is no property
#[test]
fn an_unknown_property_is_told_to_developers() {
    let body = "print(sprintf(\"%v\\n\", getproperty(99))); setproperty(98, 1);";
    let spec = Spec {
        settings: &[("developer", "1")],
        ..Spec::default()
    };
    assert_eq!(
        view_of(body, spec).1,
        "GetViewFlag: 99 not recognised\n0 0 0\nSetViewFlag: 98 not recognised\n"
    );
}

// spec CSM-17.4: `setproperty` of nothing gives the property, and warns
#[test]
fn a_property_set_to_nothing_is_only_asked() {
    let said = printed(
        "clearscene(); vector v = '0 0 0'; v_x = setproperty(5); print(sprintf(\"%v\", v));",
    );
    assert!(said.contains("wrong argument count"), "{said}");
    assert!(said.ends_with("320 0 0"), "{said}");
}

// spec CSM-17.3: a program for the status bar is not told where the player is
#[test]
fn a_program_for_the_status_bar_has_no_view() {
    let source = source_of(
        "void(vector size, float scores) CSQC_DrawHud = {
        print(sprintf(\"%v %v %v\", getproperty(204), getproperty(33), getproperty(11))); };",
        "",
    );
    let spec = Spec {
        access: Access::HudOnly,
        ..Spec::default()
    };
    let mut client = viewing(&source, spec);
    let bar = (HudFunction::Bar, Scores::Both);
    let is_drawn = client.with(|program, progs, lent| program.draw_hud(progs, lent, bar));
    assert!(is_drawn.unwrap());
    let said = client.printed();
    assert!(said.contains("game access is blocked"), "{said}");
    assert!(said.ends_with("320 240 0 0 0 0 0 0 0"), "{said}");
}

// spec CSM-17.3: a program for DarkPlaces has sizes in pixels, and no fog
// spec CSM-17.4: it also gives them in pixels
#[test]
fn a_program_for_darkplaces_has_sizes_in_pixels() {
    let body = "clearscene(); print(sprintf(\"%v|%v|%v\", getproperty(4), getproperty(400), getproperty(202)));
        setproperty(4, '320 480 0'); renderscene();";
    let spec = Spec {
        crc: Some(DARKPLACES),
        ..Spec::default()
    };
    let (drawings, said) = view_of(body, spec);
    assert_eq!(said, "640 480 0|1 0 0|0 0 0");
    let [Drawing::Scene(scene)] = drawings.as_slice() else {
        panic!("{drawings:?}");
    };
    assert_eq!(scene.view.area.size, [160.0, 240.0]);
}

// spec CSM-17.4: another player's view starts at that player's eyes, unless the program says not
#[test]
fn another_player_has_a_view_of_its_own() {
    let body = "
    setproperty(11, '0 0 0');
    setproperty(202, 1, 0); print(sprintf(\"%v|%v\\n\", getproperty(202), getproperty(11)));
    setproperty(202, 0); print(sprintf(\"%v|%v\\n\", getproperty(202), getproperty(11)));
    clearscene(1); print(sprintf(\"%v|%v\\n\", getproperty(202), getproperty(11)));";
    let mut client = viewing(&source_of("", body), Spec::default());
    client.frame.seats.push(Seat {
        eye: Vec3::new(7.0, 7.0, 7.0),
        ..Seat::default()
    });
    assert_eq!(
        drawn(&mut client).1,
        "1 0 0|0 0 0\n0 0 0|1.0625 2.0625 12.0625\n1 0 0|7.0625 7.0625 7.0625\n"
    );
}

// spec CSM-17.2: the room that is drawn as the sky is the server's until the program says another
#[test]
fn the_room_of_the_sky_is_kept() {
    let body = "clearscene(); print(sprintf(\"%v\", getproperty(222)));
        setproperty(222, '4 5 6', '0 0 1', 45); renderscene();";
    let mut spec = Spec::default();
    spec.frame.sky_room = Some(SkyRoom {
        place: Vec3::new(1.0, 2.0, 3.0),
        spin: [0.0; 4],
    });
    let (drawings, said) = view_of(body, spec);
    assert_eq!(said, "1 2 3");
    let [Drawing::Scene(scene)] = drawings.as_slice() else {
        panic!("{drawings:?}");
    };
    let expected = SkyRoom {
        place: Vec3::new(4.0, 5.0, 6.0),
        spin: [0.0, 0.0, 1.0, 45.0],
    };
    assert_eq!(scene.view.sky_room, Some(expected));
}

// spec CSM-17.5: what is drawn goes to a texture of the program's from then on, whose size the
// next view has, and to the screen again when the view is over
#[test]
fn a_program_draws_to_a_texture() {
    let body = "setproperty(212, \"small\", 1, '64 32 0');
        setproperty(209, \"read\", -2, '8 8 0');
        clearscene(); print(sprintf(\"%v\", getproperty(4)));
        setproperty(209, \"\");";
    let (drawings, said) = view_of(body, Spec::default());
    assert_eq!(said, "64 32 0");
    let used = |slot, name: &[u8], made| {
        Drawing::Texture(TextureUse {
            slot,
            name: name.to_vec(),
            made,
        })
    };
    let size = |format, size, filter| {
        Some(TextureSize {
            format,
            size,
            filter,
        })
    };
    assert_eq!(
        drawings,
        [
            used(
                TextureSlot::Target(0),
                b"small",
                size(1, [64, 32], TextureFilter::Linear)
            ),
            used(
                TextureSlot::Source,
                b"read",
                size(2, [8, 8], TextureFilter::Nearest)
            ),
            used(TextureSlot::Source, b"", None),
            used(TextureSlot::Target(0), b"", None),
        ]
    );
}

// spec CSM-17.5: numbers for the program's own shaders are read from its memory, up to 256 bytes
#[test]
fn a_view_has_numbers_for_shaders() {
    let scene = scene("float *data = memalloc(300); data[1] = 1; setproperty(221, data, 300);");
    let data = &scene.view.user_data;
    assert_eq!(data.len(), 256);
    assert_eq!(data.get(..8).unwrap(), [0, 0, 0, 0, 0, 0, 0x80, 0x3f]);
    let failed = failure("setproperty(221, (float*)-1i, 4i);");
    assert!(failed.contains("invalid pointer"), "{failed}");
}

// spec CSM-17.6: `V_CalcRefdef` puts the eyes over another place
#[test]
fn the_engines_own_view_can_be_of_another_place() {
    let source = source_of(
        "void(entity e, float flags) V_CalcRefdef = #640;",
        "entity e = spawn(); e.origin = '500 0 -10'; setproperty(15, '1 1 1'); V_CalcRefdef(e, 0);
         print(sprintf(\"%v|%v\", getproperty(11), getproperty(15)));",
    );
    let said = drawn(&mut viewing(&source, Spec::default())).1;
    assert_eq!(said, "501.062 2.0625 12.0625|10 20 0");
}

// spec CSM-17.7: a scene has the view as it is when it is drawn, less what the status bar takes
#[test]
fn a_scene_has_the_view_of_its_time() {
    let body = "clearscene(); setproperty(20, 1); renderscene();
        setproperty(11, '5 5 5'); setproperty(20, 0); renderscene();";
    let spec = Spec {
        settings: &[("cl_sbar", "1")],
        ..Spec::default()
    };
    let (drawings, _) = view_of(body, spec);
    let [Drawing::Scene(first), Drawing::Scene(second)] = drawings.as_slice() else {
        panic!("{drawings:?}");
    };
    let rect = |size| Rect {
        corner: [0.0; 2],
        size,
    };
    assert_eq!(first.view.laid_out, rect([320.0, 192.0]));
    assert_eq!(first.view.status_bar, Visibility::Shown);
    assert_eq!(second.view.laid_out, rect([320.0, 240.0]));
    assert_eq!(second.view.origin, Vec3::splat(5.0));
    assert!(second.view.fov.across.iter().all(|across| *across > 0.0));
}

// spec CSM-17.9: `project` gives a place on the screen, and `unproject` the place in the map
// again; the first has depths from -1, the second from 0
// spec CSM-17.10: for DarkPlaces the depth is the distance, for both
#[test]
fn a_place_goes_to_the_screen_and_back() {
    let body = |scale: &str| {
        format!(
            "clearscene(); setproperty(11, '0 0 0'); setproperty(15, '0 0 0'); setproperty(203, 90);
             renderscene();
             vector middle = project('64 0 0'); print(sprintf(\"%.0f %.0f %.0f\", middle_x, middle_y, middle_z));
             vector v = project('64 20 -10'); {scale}; v = unproject(v);
             print(sprintf(\"|%.0f %.0f %.0f\", v_x, v_y, v_z));"
        )
    };
    let said = printed(&body("v_z = (v_z + 1) / 2"));
    assert!(said.starts_with("160 120 "), "{said}");
    assert!(said.ends_with("|64 20 -10"), "{said}");
    let spec = Spec {
        crc: Some(DARKPLACES),
        ..Spec::default()
    };
    let (_, said) = view_of(&body("v_z = v_z"), spec);
    assert_eq!(said, "160 120 64|64 20 -10");
}

// spec CSM-18.1: an entity is drawn as its fields say, and not at all without a model
#[test]
fn an_entity_is_drawn_as_its_fields_say() {
    let scene = scene(
        "addentity(spawn());
        entity e = thing(); entity other_end = spawn(); other_end.oldorigin = '1 1 1';
        e.origin = '1 2 3'; e.angles = '0 90 0'; e.skin = 4; e.scale = 2; e.alpha = 0.5;
        e.colormod = '1 0.5 0'; e.glowmod = '0 1 0'; e.fatness = 3; e.drawflags = 5; e.abslight = 6;
        e.oldorigin = '10 10 10'; e.enemy = other_end; e.frame = 7;
        addentity(e);
        e = thing(); e.entnum = 12; addentity(e);",
    );
    let [first, second] = own(&scene)[..] else {
        panic!("{scene:?}");
    };
    assert_eq!(first.model_name, MODEL);
    assert!(first.key < 0, "{first:?}");
    assert_eq!(first.origin, Vec3::new(1.0, 2.0, 3.0));
    assert_eq!(first.old_origin, Vec3::splat(9.0));
    let [forward, left, _] = first.axes;
    assert!((forward - Vec3::new(0.0, 1.0, 0.0)).length() < 0.001);
    assert!((left - Vec3::new(-1.0, 0.0, 0.0)).length() < 0.001);
    let [_, yaw, _] = first.angles;
    assert_eq!(
        [yaw, first.scale, first.alpha, first.fatness],
        [90.0, 2.0, 0.5, 3.0]
    );
    assert_eq!(first.tint, Some(Vec3::new(1.0, 0.5, 0.0)));
    assert_eq!(first.glow, Vec3::new(0.0, 1.0, 0.0));
    assert_eq!([first.skin, first.draw_flags, first.own_light], [4, 5, 6]);
    let state = first.shown.state();
    assert_eq!(state.regular.blends[0].animation, 7);

    assert_eq!(second.key, 12);
    assert_eq!([second.scale, second.alpha], [1.0, 1.0]);
    assert_eq!((second.tint, second.glow), (None, Vec3::splat(1.0)));
}

// spec CSM-18.1: the world and an entity that is gone are not drawn, and the program is warned
#[test]
fn an_entity_that_is_gone_is_not_drawn() {
    for gone in ["world", "e"] {
        let body = format!(
            "clearscene(); entity e = thing(); remove(e); addentity({gone}); renderscene();"
        );
        let (drawings, said) = view_of(&body, Spec::default());
        assert!(
            said.contains("Tried drawing a free/removed/world entity"),
            "{said}"
        );
        let [Drawing::Scene(scene)] = drawings.as_slice() else {
            panic!("{drawings:?}");
        };
        assert!(scene.parts.is_empty());
    }
}

// spec CSM-18.2: bits of `renderflags` and `effects` say how an entity is drawn
#[test]
fn flags_say_how_an_entity_is_drawn() {
    let ways = |fields: &str| {
        let scene = scene(&format!("entity e = thing(); {fields} addentity(e);"));
        own(&scene)[0].drawn_as
    };
    let all = [
        ("e.renderflags = 1;", DrawnAs::NEAR),
        ("e.renderflags = 1;", DrawnAs::WEAPON),
        ("e.renderflags = 2;", DrawnAs::EXTERNAL),
        ("e.renderflags = 4;", DrawnAs::NEAR),
        ("e.renderflags = 8;", DrawnAs::ADDED),
        ("e.renderflags = 32;", DrawnAs::NO_SHADOW),
        ("e.renderflags = 1024;", DrawnAs::FIRST_PERSON),
        ("e.effects = 32;", DrawnAs::ADDED),
        ("e.effects = 512;", DrawnAs::FULL_BRIGHT),
        ("e.effects = 4096;", DrawnAs::NO_SHADOW),
        ("e.effects = 8192;", DrawnAs::THROUGH_WALLS),
        ("e.effects = 256; e.renderflags = 1;", DrawnAs::STEADY),
    ];
    for (fields, way) in all {
        assert!(ways(fields).has(way), "{fields}");
    }
    assert_eq!(ways(""), DrawnAs::default());
    // Only a weapon can be steady.
    assert_eq!(ways("e.effects = 256;"), DrawnAs::default());
    let scene = scene(
        "entity e = thing(); e.renderflags = 16; e.angles = '0 45 0'; e.scale = 3;
         v_forward = '0 0 1'; v_right = '0 1 0'; v_up = '1 0 0'; addentity(e);",
    );
    let drawn = own(&scene)[0];
    let axes = [
        Vec3::new(0.0, 0.0, 1.0),
        Vec3::new(0.0, -1.0, 0.0),
        Vec3::new(1.0, 0.0, 0.0),
    ];
    assert_eq!(
        (drawn.axes, drawn.angles, drawn.scale),
        (axes, [0.0; 3], 1.0)
    );
}

// spec CSM-18.3: `colormap` is a player, whose clothes the entity has, or two colours
#[test]
fn an_entity_has_the_colors_of_a_player() {
    let row = ClothesColor::Row;
    let clothes = |map: i32| {
        let mut spec = Spec::default();
        spec.frame.players[1] = Player {
            shirt: row(3),
            trousers: row(4),
            ..Player::default()
        };
        let body = format!(
            "clearscene(); entity e = thing(); e.colormap = {map}; addentity(e); renderscene();"
        );
        let scene = scene_with("", &body, spec);
        let drawn = own(&scene)[0];
        (drawn.player, drawn.shirt, drawn.trousers)
    };
    assert_eq!(clothes(0), (None, row(1), row(6)));
    assert_eq!(clothes(2), (Some(1), row(3), row(4)));
    assert_eq!(clothes(1024 + 0x5a), (None, row(5), row(10)));
}

// spec CSM-18.4: a shader has a number by its name, which `forceshader` names it by
#[test]
fn an_entity_can_have_a_shader_of_the_programs() {
    let body = "clearscene();
        float first = shaderforname(\"one\"); float second = shaderforname(\"two\", \"{ map\", \" x }\");
        print(sprintf(\"%g %g\", second - first, shaderforname(\"one\") - first));
        entity e = thing(); addentity(e); e.forceshader = second; addentity(e); renderscene();";
    let (drawings, said) = view_of(body, Spec::default());
    assert_eq!(said, "1 0");
    let [Drawing::Scene(scene)] = drawings.as_slice() else {
        panic!("{drawings:?}");
    };
    let [plain, painted] = own(scene)[..] else {
        panic!("{scene:?}");
    };
    assert_eq!(plain.shader, None);
    let shader = painted.shader.as_ref().unwrap();
    assert_eq!(shader.name, b"two");
    assert_eq!(shader.script.as_deref(), Some(&b"{ map x }"[..]));
}

/// Four entities: one that is asked for, one that says no, one that goes, and one with no mask.
const MASKED: &str = "
float() yes = { print(ftos(self.skin)); return 0; };
float() no = { print(ftos(self.skin)); return 1; };
float() gone = { print(ftos(self.skin)); remove(self); return 0; };
void(float skin_, float() before, float mask) put = {
    entity e = thing(); e.skin = skin_; e.predraw = before; e.drawmask = mask; };
void() put_all = { put(1, yes, 4); put(2, no, 4); put(3, gone, 4); put(4, yes, 8); put(5, __NULL__, 12); };
void() ticks = { print(\"t\"); };
";

// spec CSM-18.5: `addentities` adds the engine's own entities, then the program's whose mask has a
// bit in common and whose `predraw` gives 0, then the weapon and the effects
#[test]
fn entities_are_added_by_their_masks() {
    let body = "clearscene(); put_all(); self = world; addentities(7); print(self == world ? \" same\" : \" not\"); renderscene();";
    let source = source_of(MASKED, body);
    let (drawings, said) = drawn(&mut viewing(&source, Spec::default()));
    assert_eq!(said, "123 same");
    let [Drawing::Scene(scene)] = drawings.as_slice() else {
        panic!("{drawings:?}");
    };
    assert_eq!(skins(scene), [1, 5]);
    let engines: Vec<_> = scene.parts.iter().collect();
    assert!(matches!(
        engines[..],
        [
            ScenePart::Engines(EnginesOwn::Entities),
            ScenePart::Own(_),
            ScenePart::Own(_),
            ScenePart::Engines(EnginesOwn::Weapon),
            ScenePart::Engines(EnginesOwn::Effects),
        ]
    ));
    let scene = scene_with(
        MASKED,
        "clearscene(); put_all(); addentities(8); renderscene();",
        Spec::default(),
    );
    assert_eq!(skins(&scene), [4, 5]);
    assert_eq!(scene.parts.len(), 2);
}

// spec CSM-18.5: for DarkPlaces each entity thinks and has its `predraw` run whatever its mask is,
// and what `predraw` gives does not count
#[test]
fn darkplaces_runs_every_entity() {
    let body = "clearscene(); put_all(); entity e = thing(); e.think = ticks; e.nextthink = 0.01;
        addentities(4); renderscene();";
    let source = source_of(MASKED, body);
    let spec = Spec {
        crc: Some(DARKPLACES),
        ..Spec::default()
    };
    let (drawings, said) = drawn(&mut viewing(&source, spec));
    assert_eq!(said, "1234t");
    let [Drawing::Scene(scene)] = drawings.as_slice() else {
        panic!("{drawings:?}");
    };
    assert_eq!(skins(scene), [1, 2, 5]);
}

// spec CSM-18.6: `removeentity` takes an entity out again, and also the engine's of its number
#[test]
fn an_entity_is_taken_out_of_the_scene() {
    let scene = scene(
        "entity a = thing(), b = thing(); a.skin = 1; b.skin = 2; b.entnum = 12;
         addentities(1); addentity(a); addentity(b); addentity(a); removeentity(a); removeentity(b);",
    );
    assert_eq!(skins(&scene), [0_i32; 0]);
    let last = scene.parts.last().unwrap();
    assert_eq!(*last, ScenePart::Without(EdictNumber::new(12)));
}

// spec CSM-18.7: the entity whose view it is shows only in mirrors, every other one always, and
// weapons go
#[test]
fn a_scene_is_seen_by_one_entity() {
    let scene = scene(
        "entity e = thing(); e.skin = 1; e.entnum = 12; addentity(e);
         e = thing(); e.skin = 2; e.renderflags = 2; addentity(e);
         e = thing(); e.skin = 3; e.renderflags = 1; addentity(e);
         setproperty(206, 12);",
    );
    let seen = own(&scene);
    let is_external = |drawn: &&DrawnEntity| (drawn.skin, drawn.drawn_as.has(DrawnAs::EXTERNAL));
    let seen: Vec<_> = seen.iter().map(is_external).collect();
    assert_eq!(seen, [(1, true), (2, false)]);
    assert_eq!(scene.parts.last(), Some(&ScenePart::SeenBy(12)));
}

fn effects_of(body: &str) -> (Vec<Effect>, String) {
    let mut client = viewing(&source_of("", body), Spec::default());
    let is_drawn = client.with(|program, progs, lent| program.draw_view(progs, lent));
    assert!(is_drawn.unwrap());
    (client.program.take_asked().effects, client.printed())
}

// spec CSM-18.8: `makestatic` leaves a picture of the entity in the map, and the entity goes
#[test]
fn an_entity_stays_in_the_map_for_good() {
    let (effects, said) = effects_of(
        "entity e = thing(); e.classname = \"torch\"; e.skin = 3; e.light_lev = 200; e.color = '1 0 0';
         e.pflags = 128; e.style = 5; makestatic(e); e = search(world, classname, \"torch\");
         print(e ? \"there\" : \"gone\"); makestatic(spawn());",
    );
    assert_eq!(said, "gone");
    let [Effect::StaticEntity(entity)] = effects.as_slice() else {
        panic!("{effects:?}");
    };
    assert_eq!((entity.drawn.skin, entity.light_level), (3, 200.0));
    assert_eq!(entity.light_color, Vec3::new(1.0, 0.0, 0.0));
    assert_eq!((entity.light_flags, entity.light_style), (128, 5));
}

// spec CSM-18.1: the program may say what light an entity has
// spec CSM-18.11: a mark on the walls is a part of the scene
#[test]
fn a_scene_has_light_and_marks_of_the_programs() {
    let scene = scene(
        "addentity_lighting(thing(), '0 0 1', '0.5 0.5 0.5', '0.25 0 0');
         adddecal(\"scorch\", '1 2 3', '0 0 0.1', '0.1 0 0', '1 1 0', 0.5);",
    );
    let lighting = Lighting {
        direction: Vec3::new(0.0, 0.0, 1.0),
        average: Vec3::splat(0.5),
        range: Vec3::new(0.25, 0.0, 0.0),
    };
    assert_eq!(own(&scene)[0].lighting, Some(lighting));
    let decal = Decal {
        shader: b"scorch".to_vec(),
        place: Vec3::new(1.0, 2.0, 3.0),
        up: Vec3::new(0.0, 0.0, 0.1),
        side: Vec3::new(0.1, 0.0, 0.0),
        color: Vec3::new(1.0, 1.0, 0.0),
        alpha: 0.5,
    };
    assert_eq!(scene.decals, [decal]);
}

/// Draws a polygon with a corner for each of `places`.
fn polygon(begin: &str, places: &[&str], end: &str) -> String {
    let corners = places
        .iter()
        .map(|place| format!("R_PolygonVertex({place}, '0.5 1 0', '1 0 0', 0.25);"));
    let corners: Vec<_> = corners.collect();
    format!("{begin} {} {end}", corners.join(" "))
}

const TRIANGLE: [&str; 3] = ["'0 0 0'", "'1 0 0'", "'0 1 0'"];
const END: &str = "R_EndPolygon();";

fn style(shader: &str, mixing: Mixing, sides: Sides) -> PolygonStyle {
    PolygonStyle {
        shader: shader.as_bytes().to_vec(),
        mixing,
        sides,
    }
}

// spec CSM-19.1: the flags say how polygons are mixed, from where they are seen, and whether they
// are on the screen, which a third parameter may also say
#[test]
fn polygons_are_drawn_in_the_way_that_they_begin() {
    let drawn = |begin: &str| {
        let body = polygon(begin, &TRIANGLE, END);
        let body = format!("clearscene(); {body} renderscene();");
        let (drawings, _) = view_of(&body, Spec::default());
        match drawings.as_slice() {
            [Drawing::Scene(scene)] => {
                let [polygons] = scene.polygons.as_slice() else {
                    panic!("{scene:?}");
                };
                ("map", polygons.style.clone())
            }
            [Drawing::Polygons(polygons), Drawing::Scene(scene)] => {
                assert!(scene.polygons.is_empty());
                ("screen", polygons.style.clone())
            }
            _ => panic!("{drawings:?}"),
        }
    };
    let (front, both) = (Sides::Front, Sides::Both);
    let ways = [
        ("R_BeginPolygon(\"s\");", "map", Mixing::Shaders, front),
        ("R_BeginPolygon(\"s\", 1);", "map", Mixing::Added, front),
        ("R_BeginPolygon(\"s\", 2);", "map", Mixing::Blended, front),
        (
            "R_BeginPolygon(\"s\", 4);",
            "screen",
            Mixing::Shaders,
            front,
        ),
        ("R_BeginPolygon(\"s\", 1024);", "map", Mixing::Shaders, both),
        (
            "R_BeginPolygon(\"s\", 0, 1);",
            "screen",
            Mixing::Shaders,
            front,
        ),
        (
            "R_BeginPolygon(\"s\", 4, 0);",
            "map",
            Mixing::Shaders,
            front,
        ),
    ];
    for (begin, space, mixing, sides) in ways {
        assert_eq!(drawn(begin), (space, style("s", mixing, sides)), "{begin}");
    }
}

// spec CSM-19.1: for DarkPlaces a polygon is on the screen or in the map as what was drawn last
// was, and is seen from both sides
#[test]
fn darkplaces_guesses_where_polygons_are() {
    let triangle = polygon("R_BeginPolygon(\"s\", 0);", &TRIANGLE, END);
    let body = format!("{triangle} clearscene(); {triangle} renderscene();");
    let spec = Spec {
        crc: Some(DARKPLACES),
        ..Spec::default()
    };
    let (drawings, said) = view_of(&body, spec);
    assert!(said.contains("guessing 2d mode"), "{said}");
    let [Drawing::Polygons(flat), Drawing::Scene(scene)] = drawings.as_slice() else {
        panic!("{drawings:?}");
    };
    assert_eq!(flat.style.sides, Sides::Both);
    assert_eq!(scene.polygons.len(), 1);
}

fn polygons(body: &str) -> Vec<Polygons> {
    scene(body).polygons
}

// spec CSM-19.2: two corners are a line, more are a fan, and polygons that are drawn alike are
// drawn together
#[test]
fn a_polygon_is_a_fan_of_triangles() {
    let begin = "R_BeginPolygon(\"s\");";
    let square = ["'0 0 0'", "'1 0 0'", "'1 1 0'", "'0 1 0'"];
    let both = [
        polygon(begin, &square, END),
        polygon("", &TRIANGLE, END),
        polygon(begin, &TRIANGLE[..2], END),
    ];
    let found = polygons(&both.join(" "));
    let [solid, line] = found.as_slice() else {
        panic!("{found:?}");
    };
    assert_eq!(solid.shape, Shape::Triangles);
    assert_eq!(solid.indices, [0, 1, 2, 0, 2, 3, 4, 5, 6]);
    let corner = Vertex {
        place: Vec3::new(1.0, 1.0, 0.0),
        texture: [0.5, 1.0],
        color: [1.0, 0.0, 0.0, 0.25],
    };
    assert_eq!(solid.vertices[2], corner);
    assert_eq!((line.shape, &line.indices[..]), (Shape::Lines, &[0, 1][..]));
    // Without a polygon that has begun there is nothing to end.
    assert!(polygons(&polygon("", &TRIANGLE, END)).is_empty());
    let after = format!("{} clearscene();", polygon(begin, &TRIANGLE, END));
    assert!(polygons(&after).is_empty());
}

// spec CSM-19.3: a ribbon stands across both its line and the way to the eye
#[test]
fn a_ribbon_faces_the_eye() {
    let line = ["'100 0 0'", "'100 50 0'", "'100 100 0'"];
    let ribbon = polygon(
        "R_BeginPolygon(\"s\");",
        &line,
        "R_EndPolygonRibbon(4, '1 0 0');",
    );
    let found = polygons(&format!("setproperty(11, '0 0 0'); {ribbon}"));
    let [band] = found.as_slice() else {
        panic!("{found:?}");
    };
    assert_eq!(band.vertices.len(), 6);
    assert_eq!(band.indices.len(), 12);
    let (one, other) = band.vertices.split_at(3);
    for (at, (one, other)) in one.iter().zip(other).enumerate() {
        // The line runs along Y before an eye in its plane, so the band stands up along Z. It is
        // narrower where the eye looks along it.
        let across = one.place - other.place;
        let middle = (one.place + other.place) * 0.5;
        let width = 8.0 * 100.0 / middle.length();
        assert!((across.z().abs() - width).abs() < 0.01, "{at}: {across:?}");
        assert_eq!([across.x(), across.y()], [0.0; 2], "{at}");
        assert_eq!((one.texture, other.texture), ([1.5, 1.0], [0.5, 1.0]));
    }
    let short = polygon(
        "R_BeginPolygon(\"s\");",
        &line[..1],
        "R_EndPolygonRibbon(4, '1 0 0');",
    );
    assert!(polygons(&short).is_empty());
}

// spec CSM-19.4: many triangles are read from the program's memory at once
#[test]
fn triangles_are_read_from_memory() {
    let soup = |flags: &str| {
        polygons(&format!(
            "float *corners = memalloc(36 * 3); int *order = memalloc(4 * 4);
             corners[9] = 1; corners[9 + 3] = 0.5; corners[9 + 8] = 1; corners[18 + 1] = 2;
             order[0] = 2i; order[1] = 1i; order[2] = 0i; order[3] = 1i;
             addtrisoup_simple(\"s\", {flags}, corners, order, 4i);"
        ))
    };
    let found = soup("1i");
    let [polygons] = found.as_slice() else {
        panic!("{found:?}");
    };
    assert_eq!(polygons.style, style("s", Mixing::Added, Sides::Front));
    let places: Vec<_> = polygons
        .vertices
        .iter()
        .map(|corner| corner.place)
        .collect();
    let (x, y) = (Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 2.0, 0.0));
    assert_eq!(places, [y, x, Vec3::ZERO, x]);
    assert_eq!(polygons.vertices[1].texture, [0.5, 0.0]);
    assert_eq!(polygons.vertices[1].color, [0.0, 0.0, 0.0, 1.0]);
    assert_eq!(soup("2048i")[0].shape, Shape::Lines);
    let failed = failure("addtrisoup_simple(\"s\", 0i, (void*)0i, (int*)4i, 3i);");
    assert!(failed.contains("invalid vertexes pointer"), "{failed}");
    let failed = failure("addtrisoup_simple(\"s\", 0i, memalloc(36), (int*)0i, 3i);");
    assert!(failed.contains("invalid indexes pointer"), "{failed}");
}

fn light(body: &str) -> DynamicLight {
    let scene = scene(body);
    let [light] = scene.lights.as_slice() else {
        panic!("{:?}", scene.lights);
    };
    light.clone()
}

// spec CSM-20.1: a light of the program's is in the next scene, and `clearscene` ends it
// spec CSM-20.2: what the call does not say has a value of its own
#[test]
fn a_light_is_for_one_scene() {
    let light = light("dynamiclight_add('1 2 3', 200, '1 0.5 0', 3, \"cube\", 1);");
    assert_eq!(light.origin, Vec3::new(1.0, 2.0, 3.0));
    assert_eq!((light.radius, light.style), (200.0, 3));
    assert_eq!(light.color, Vec3::new(1.0, 0.5, 0.0));
    assert_eq!((&light.cube_map[..], light.corona), (&b"cube"[..], 0.0));
    let plain = scene("dynamiclight_add('0 0 0', 200, '1 1 1');");
    assert_eq!(plain.lights[0].corona, 1.0);
    assert_eq!(plain.lights[0].strengths, Vec3::new(0.0, 1.0, 4.0));
    assert_ne!(plain.lights[0].flags, light.flags);

    let gone = scene("dynamiclight_add('0 0 0', 200, '1 1 1'); clearscene();");
    assert!(gone.lights.is_empty());
    let stays = scene("dynamiclight_spawnstatic('0 0 0', 200, '1 1 1'); clearscene();");
    assert_eq!(stays.lights.len(), 1);
}

// spec CSM-20.1: a light where the program's own entity is takes the place of that entity's last
#[test]
fn an_entity_has_one_light() {
    let lights = |second: &str| {
        let body = format!(
            "self = thing(); self.origin = '5 5 5'; float a = dynamiclight_add('5 5 5', 100, '1 1 1');
             float b = dynamiclight_add('{second}', 300, '1 1 1'); print(a == b ? \"\" : \"two\");"
        );
        scene(&body).lights.len()
    };
    assert_eq!(lights("5 5 5"), 1);
    assert_eq!(lights("5 5 6"), 2);
}

// spec CSM-20.3: `dynamiclight_set` changes a field of a light
// spec CSM-20.4: `dynamiclight_get` gives it again
#[test]
fn the_fields_of_a_light_can_be_changed() {
    let make = "float n = dynamiclight_spawnstatic('1 2 3', 200, '1 1 1');";
    for field in [2, 3, 4, 6, 7, 8, 10, 11, 12, 14, 16, 18] {
        let body = format!(
            "{make} dynamiclight_set(n, {field}, 8); float f = dynamiclight_get(n, {field}); print(ftos(f));"
        );
        assert_eq!(printed(&body), "8", "{field}");
    }
    for field in [0, 1, 5, 13, 15] {
        let body = format!(
            "{make} dynamiclight_set(n, {field}, '1 2 3'); vector v = dynamiclight_get(n, {field}); print(sprintf(\"%v\", v));"
        );
        assert_eq!(printed(&body), "1 2 3", "{field}");
    }
    for field in [9, 17] {
        let body = format!(
            "{make} dynamiclight_set(n, {field}, \"az\"); string s = dynamiclight_get(n, {field}); print(s);"
        );
        assert_eq!(printed(&body), "az", "{field}");
    }
    let body = format!(
        "{make} entity e = thing(), of; e.skin = 5; dynamiclight_set(n, 19, e); of = dynamiclight_get(n, 19);
         print(ftos(of.skin)); of = dynamiclight_get(n, 99); print(of ? \"some\" : \" none\");
         float count = dynamiclight_get(-1, -1); print(count > n ? \" more\" : \" less\");"
    );
    assert_eq!(printed(&body), "5 none more");
    let turned = light(&format!("{make} dynamiclight_set(n, 5, '0 90 0');"));
    let [forward, ..] = turned.axes;
    assert!((forward - Vec3::new(0.0, 1.0, 0.0)).length() < 0.001);
}

// spec CSM-20.3: a number up to 1000 becomes a light, and one above does not
#[test]
fn a_light_can_be_given_a_number() {
    let lights = |number: i32| {
        scene(&format!(
            "dynamiclight_set({number}, 0, '1 2 3'); dynamiclight_set({number}, 2, 50);"
        ))
        .lights
        .len()
    };
    assert_eq!(
        [lights(-1), lights(70), lights(1000), lights(1001)],
        [0, 1, 1, 0]
    );
}

// spec CSM-20.5: a light that moves gets smaller and darker until it ends
#[test]
fn a_light_fades() {
    let source = source_of(
        "float n;",
        "if (!n) { n = dynamiclight_add('0 0 0', 100, '1 1 0.01'); dynamiclight_set(n, 14, 1000);
             dynamiclight_set(n, 16, 200); dynamiclight_set(n, 15, '1 0 1'); }
         clearscene(); renderscene();",
    );
    let mut client = viewing(&source, Spec::default());
    client.frame.frame_time = 0.1;
    let mut next = || {
        let (drawings, _) = drawn(&mut client);
        let [Drawing::Scene(scene)] = drawings.as_slice() else {
            panic!("{drawings:?}");
        };
        scene.lights.first().cloned()
    };
    let first = next().unwrap();
    let second = next().unwrap();
    let step = first.radius - second.radius;
    assert!((step - 20.0).abs() < 0.01, "{first:?} {second:?}");
    assert!(second.color.x() < first.color.x());
    assert_eq!((second.color.y(), second.color.z()), (1.0, 0.0));
    let left = core::iter::from_fn(&mut next).take(100).count();
    assert!(left < 100);
}

// spec CSM-14.6: the program says where a player hears from
// spec CSM-14.7: it may describe an echo
#[test]
fn a_program_says_what_is_heard() {
    let (effects, _) = effects_of(
        "SetListener('1 2 3', '1 0 0', '0 -1 0', '0 0 1');
         player_localentnum = 4; SetListener('1 2 3', '1 0 0', '0 -1 0', '0 0 1', 2, '5 6 7');
         int *p = memalloc(8); p[1] = 258i; setup_reverb(2, p, 8i);",
    );
    let [
        Effect::Listener(first),
        Effect::Listener(second),
        Effect::Reverb(echo),
    ] = effects.as_slice()
    else {
        panic!("{effects:?}");
    };
    let expected = Listener {
        seat: 0,
        entity: EdictNumber::new(4),
        origin: Vec3::new(1.0, 2.0, 3.0),
        velocity: Vec3::new(5.0, 6.0, 7.0),
        forward: Vec3::new(1.0, 0.0, 0.0),
        right: Vec3::new(0.0, -1.0, 0.0),
        up: Vec3::new(0.0, 0.0, 1.0),
        reverb: 2,
    };
    assert_eq!(second, &expected);
    assert_eq!((first.reverb, first.velocity), (0, Vec3::ZERO));
    let described = Reverb {
        number: 2,
        properties: vec![0, 0, 0, 0, 2, 1, 0, 0],
    };
    assert_eq!(echo, &described);
    let failed = failure("setup_reverb(0, (void*)-1i, 4i);");
    assert!(failed.contains("invalid reverb pointer"), "{failed}");
}

// spec CSM-10.7: `breakpoint` prints a warning and the program goes on
// spec CSM-12.12: `walkmove` moves the program's own entity over the floor
// spec CSM-10.8: a command that the program registers comes to it
#[test]
fn a_program_walks_and_has_commands() {
    let source = source_of(
        "float(string line) CSQC_ConsoleCommand = { print(\"<\", line, \">\"); return 1; };",
        "breakpoint(); registercommand(\"wave\", \"Waves\"); self = spawn(); self.solid = 3;
         setsize(self, '-16 -16 -24', '16 16 32'); setorigin(self, '0 0 24'); self.flags = 512;
         float ok = walkmove(90, 8); print(sprintf(\"%g %.0f\", ok, self.origin_y));
         self.flags = 0; print(sprintf(\" %g\", walkmove(90, 8)));",
    );
    let (_, said) = drawn(&mut viewing(&source, Spec::default()));
    assert!(said.contains("break statement"), "{said}");
    assert!(said.ends_with("1 8 0"), "{said}");
}

/// Draws a view of a program whose `thing` has a model with bones.
fn with_bones(before: &str, body: &str) -> (Vec<Drawing>, String) {
    const BONES: &str = "models/bones.iqm";
    let bones = include_bytes!("../../../../../../docs/spec/vectors/fte-server/models/bones.iqm");
    let source = source_of(before, body).replace(MODEL, BONES);
    let mut client = Spec {
        source: &source,
        files: vec![(BONES, bones.to_vec())],
        ..Spec::default()
    }
    .start();
    drawn(&mut client)
}

// spec CSM-18.9: up to four animations and two for the lower bones are blended, and their times
// may be when they started
#[test]
fn an_entity_is_posed_by_its_fields() {
    let before = "
.float frame1time, frame2, lerpfrac, frame2time, frame3, lerpfrac3, frame4, lerpfrac4;
.float basebone, baseframe, baseframe2, baselerpfrac, baseframe1time, bonecontrol2;";
    let posed = |fields: &str| {
        let body = format!(
            "clearscene(); entity e = thing(); e.frame = 1; e.frame1time = 0.5; {fields}
             addentity(e); renderscene();"
        );
        let (drawings, _) = with_bones(before, &body);
        let [Drawing::Scene(scene)] = drawings.as_slice() else {
            panic!("{drawings:?}");
        };
        let state = own(scene)[0].shown.state();
        FrameState {
            base: state.base,
            regular: state.regular,
            base_bones: state.base_bones,
            controllers: state.controllers,
            placed: None,
        }
    };
    let blends = |region: &Region| {
        let blends = region.blends.iter();
        let blends = blends.map(|blend| (blend.animation, blend.weight));
        blends.collect::<Vec<_>>()
    };
    let state = posed(
        "e.frame2 = 2; e.lerpfrac = 0.25; e.frame2time = 1.5; e.frame3 = 3; e.lerpfrac3 = 0.125;
         e.frame4 = 4; e.lerpfrac4 = 0.125; e.bonecontrol2 = 7; e.baseframe = 9;",
    );
    let four = [(1, 0.5), (2, 0.25), (3, 0.125), (4, 0.125)];
    assert_eq!(blends(&state.regular), four);
    let [first, second, ..] = state.regular.blends;
    assert_eq!([first.time, second.time], [0.5, 1.5]);
    assert_eq!(state.controllers[1], 7.0);
    // Without `basebone` the lower bones have no animation of their own.
    assert_eq!(state.base_bones, 0);
    assert!(blends(&state.base).iter().all(|(_, weight)| *weight == 0.0));

    let state = posed("e.basebone = 3; e.baseframe = 5; e.baseframe2 = 6; e.baselerpfrac = 0.25;");
    assert_eq!(state.base_bones, 2);
    assert_eq!(blends(&state.base)[..2], [(5, 0.75), (6, 0.25)]);

    // The program's time is the server's, 3 seconds.
    let state = posed("e.renderflags = 64;");
    assert_eq!(state.regular.blends[0].time, 2.5);
}

// spec CSM-18.10: `rotatevectorsbytag` turns `v_forward`, `v_right` and `v_up` the other way from
// `gettaginfo`, and gives where the bone is along them
#[test]
fn directions_turn_with_a_bone() {
    let body = "entity e = thing(); e.origin = '10 20 30'; makevectors('0 0 0');
        vector told = gettaginfo(e, 3); vector f = v_forward, r = v_right, u = v_up;
        makevectors('0 0 0'); vector place = rotatevectorsbytag(e, 3);
        vector ahead, left, above;
        ahead_x = f_x; ahead_y = -r_x; ahead_z = u_x;
        left_x = f_y; left_y = -r_y; left_z = u_y;
        above_x = f_z; above_y = -r_z; above_z = u_z;
        float off = vlen(place - told) + vlen(ahead - v_forward) + vlen(left + v_right) + vlen(above - v_up);
        print(off < 0.01 ? \"back\" : sprintf(\"%v %v\", place, told));
        makevectors('0 0 0'); e.scale = 2; vector twice = rotatevectorsbytag(e, 3);
        print(vlen(twice - e.origin - 2 * (place - e.origin)) < 0.01 ? \" twice\" : \" else\");
        print(sprintf(\" %.0f\", vlen(v_up)));
        makevectors('0 90 0'); place = rotatevectorsbytag(e, 0);
        print(sprintf(\" %v %.0f\", place, v_forward_y));";
    let before = "vector(entity e, float tag) gettaginfo = #452; float(vector v) vlen = #12;";
    let (_, said) = with_bones(before, body);
    assert_eq!(said, "back twice 2 10 20 30 1");
}
