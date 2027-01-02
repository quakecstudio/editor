// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

#![expect(
    clippy::indexing_slicing,
    reason = "test code: a pass that is not there fails the test"
)]

use super::*;

fn setting(name: &str) -> Option<String> {
    match name {
        "one" => Some("1".into()),
        "half" => Some("0.5".into()),
        "color" => Some("0.25 0.5 1".into()),
        "empty" => Some(String::new()),
        _ => None,
    }
}

fn read(script: &str) -> Material {
    named("thing", script)
}

fn named(name: &str, script: &str) -> Material {
    Material::of_script(name, script, &setting)
}

/// The one pass that says `lines`.
fn pass(lines: &str) -> Pass {
    let material = read(&format!("{{\n{{\n{lines}\n}}\n}}"));
    assert_eq!(material.passes.len(), 1, "{lines}");
    material.passes[0].clone()
}

fn image(name: &str) -> Source {
    Source::Image(ImageUse::new(name))
}

fn files(name: &str) -> Option<Vec<u8>> {
    match name {
        "own.mat" => Some(b"{ { map from_own } }".to_vec()),
        "titled.mat" => Some(b"title\n{ { map from_titled } }".to_vec()),
        "words.mat" => Some(b"some words only".to_vec()),
        _ => None,
    }
}

// spec FTEMAT-1.1: a word ends at a space or a comma, and quotes hold one together
// spec FTEMAT-1.2: comments are no words
// spec FTEMAT-1.3: keys have no case, names of images do
#[test]
fn a_script_is_read_word_by_word() {
    let material = read(
        "{ // a comment }\n { /* another\n } */ MAP \"Gfx/My Picture\"\n BlendFunc GL_ONE GL_ZERO\n } }",
    );
    assert_eq!(material.passes[0].source, image("Gfx/My Picture"));
    assert_eq!(material.passes[0].blend, Some(Blend::OPAQUE));
    let spaced = pass("map a\nblendfunc gl_dst_color , gl_one");
    let wanted = Blend::of(Factor::TargetColor, Factor::One);
    assert_eq!(spaced.blend, Some(wanted));
}

// spec FTEMAT-1.4: a line that ends has no more words
#[test]
fn a_value_that_is_not_there_is_not_taken_from_the_next_line() {
    let pass = pass("map a\ntcmod scale 2\nrgbgen entity");
    assert_eq!(pass.moves, [Moved::Scaled([2.0, 0.0])]);
    assert_eq!(pass.color, ColorFrom::Entity);
}

// spec FTEMAT-2.1: the first of two materials of a name counts
// spec FTEMAT-2.2: the extension is left out when the whole name is not there, and arguments always
// spec FTEMAT-2.3: a file of the material's own counts first, with or without a name in it
#[test]
fn a_material_is_found_by_its_name() {
    let mut all = MaterialFiles::default();
    all.add(
        b"first { { map one } }\nown { { map late } }".to_vec(),
        Dialect::Quake3,
    );
    all.add(
        b"First\n{ { map two } }\nsecond.tga { { map three } }".to_vec(),
        Dialect::Quake3,
    );
    let source = |name| {
        let material = all.material(name, Usual::Skin, &files);
        assert_eq!(material.name, name);
        material.passes[0].source.clone()
    };
    assert_eq!(source("first"), image("one"));
    assert_eq!(source("FIRST.tga"), image("one"));
    assert_eq!(source("first#A=2"), image("one"));
    assert_eq!(source("second.tga"), image("three"));
    assert_eq!(source("own"), image("from_own"));
    assert_eq!(source("titled"), image("from_titled"));
    assert_eq!(source("words"), Source::Diffuse);
    assert_eq!(source("second"), Source::Diffuse);
}

// spec FTEMAT-2.2: a path is the same with either slash
#[test]
fn a_path_is_cleaned() {
    let all = MaterialFiles::default();
    let name = |name| all.material(name, Usual::Skin, &files).name;
    assert_eq!(name("\\gfx\\sky..\\a"), "gfx/a");
    assert_eq!(name(""), "gfx/unspecified");
}

// spec FTEMAT-2.4: a skin has its own way when no file has the name
#[test]
fn a_name_without_a_script_is_drawn_as_its_kind_is() {
    let mut all = MaterialFiles::default();
    let of = |all: &MaterialFiles, usual| all.material("a#BLEND", usual, &files);
    let skin = of(&all, Usual::Skin);
    let sources: Vec<_> = skin.passes.iter().map(|pass| pass.source.clone()).collect();
    let wanted = [
        Source::Diffuse,
        Source::Trousers,
        Source::Shirt,
        Source::Fullbright,
    ];
    assert_eq!(sources, wanted);
    assert_eq!(skin.passes[0].color, ColorFrom::Lighting);
    assert_eq!(skin.passes[0].blend, Some(Blend::ALPHA));
    assert_eq!(skin.sort, Sort::Blend);
    assert_eq!(all.material("a", Usual::Skin, &files).sort, Sort::Opaque);
    let script = Usual::Script("{ { map mine } }");
    assert_eq!(of(&all, script).passes[0].source, image("mine"));

    all.add(b"defaultskin { { map ours } }".to_vec(), Dialect::Quake3);
    assert_eq!(of(&all, Usual::Skin).passes[0].source, image("ours"));
    assert_eq!(of(&all, script).passes[0].source, image("mine"));
}

// spec FTEMAT-3.4: a script asks for the settings of the game
#[test]
fn a_file_asks_for_settings() {
    let mut all = MaterialFiles::default();
    let script = b"a {\nif R_Wire == 1\ncull none\nendif\n}";
    all.add(script.to_vec(), Dialect::Quake3);
    let hidden = |all: &MaterialFiles| all.material("a", Usual::Skin, &files).hidden;
    assert_eq!(hidden(&all), Hidden::Back);
    all.follow_settings([("r_wire", "1")]);
    assert_eq!(hidden(&all), Hidden::Neither);
    all.follow_settings([("r_wire", "0")]);
    assert_eq!(hidden(&all), Hidden::Back);
}

// spec FTEMAT-3.1: what is not known is ignored to the end of its line
#[test]
fn an_unknown_key_is_ignored() {
    let material =
        read("{\nnonsense { cull none }\ncull front\n{\nmap a\nnonsense 1 2\nrgbgen entity\n}\n}");
    assert_eq!(material.hidden, Hidden::Back);
    assert_eq!(material.passes[0].color, ColorFrom::Entity);
    for (word, hidden) in [
        ("none", Hidden::Neither),
        ("back", Hidden::Front),
        ("front", Hidden::Back),
    ] {
        assert_eq!(read(&format!("{{\ncull {word}\n}}")).hidden, hidden);
    }
}

// spec FTEMAT-3.2: a number may come from a setting or an argument
#[test]
fn numbers_come_from_settings_and_arguments() {
    let alpha = |name: &str, number: &str| {
        let script = format!("{{\n{{\nmap a\nalphagen const {number}\n}}\n}}");
        named(name, &script).passes[0].alpha
    };
    assert_eq!(alpha("a", "-0.75"), AlphaFrom::Constant(0.75));
    assert_eq!(alpha("a", "$half"), AlphaFrom::Constant(0.5));
    assert_eq!(alpha("a", "$empty"), AlphaFrom::Constant(0.0));
    assert_eq!(alpha("a#X=0.25", "$#x"), AlphaFrom::Constant(0.25));
    assert_eq!(alpha("a#x", "$#x"), AlphaFrom::Constant(1.0));
    assert_eq!(alpha("a", "$#x"), AlphaFrom::Constant(0.0));
    let color = |vector: &str| pass(&format!("map a\nrgbgen const {vector}")).color;
    let wanted = ColorFrom::Constant([0.25, 0.5, 1.0]);
    for vector in ["0.25 0.5 1", "( 0.25 0.5 1 )", "(0.25 0.5 1)", "$color"] {
        assert_eq!(color(vector), wanted, "{vector}");
    }
    assert_eq!(color("0xff0033"), ColorFrom::Constant([1.0, 0.0, 0.2]));
    assert_eq!(color("$half"), ColorFrom::Constant([0.5; 3]));
    assert_eq!(color("$missing"), ColorFrom::Constant([1.0; 3]));
}

// spec FTEMAT-3.3: conditions choose the lines
#[test]
fn conditions_choose_the_lines_that_are_read() {
    let chosen = |name: &str| {
        let script = "{\nif #A\n{\nmap a\n}\nelif #B\n{\nmap b\n}\nelse\n{\nmap c\n}\nendif\n}";
        let sources = named(name, script).passes;
        assert_eq!(sources.len(), 1, "{name}");
        sources[0].source.clone()
    };
    assert_eq!(chosen("x#A"), image("a"));
    assert_eq!(chosen("x#A#B"), image("a"));
    assert_eq!(chosen("x#B"), image("b"));
    assert_eq!(chosen("x"), image("c"));
    let nested = read("{\nif 0\nif 1\ncull none\nendif\ncull none\nendif\n}");
    assert_eq!(nested.hidden, Hidden::Back);
    for script in [
        "{\nendif\ncull none\n}",
        "{\nelse\ncull none\n}",
        "{\nif 0\nelse\nelse\ncull none\nendif\n}",
        "{\nelif 1\ncull none\n}",
    ] {
        assert_eq!(read(script).hidden, Hidden::Back, "{script}");
    }
    let deep = |levels: usize| {
        let script = format!("{{\n{}cull none\n}}", "if 1\n".repeat(levels));
        read(&script).hidden
    };
    assert_eq!(deep(7), Hidden::Neither);
    assert_eq!(deep(8), Hidden::Back);
    let mut all = MaterialFiles::default();
    all.add(b"a {\nif 0\ncull none\nendif\n}".to_vec(), Dialect::Doom3);
    let doom = all.material("a", Usual::Skin, &files);
    assert_eq!(doom.hidden, Hidden::Neither);
}

// spec FTEMAT-3.4: what a condition may be
#[test]
fn a_condition_compares_and_joins() {
    let holds = |condition: &str| {
        let script = format!("{{\nif {condition}\ncull none\nendif\n}}");
        named("a#ARG=2", &script).hidden == Hidden::Neither
    };
    for condition in [
        "1",
        "!0",
        "! 0",
        "$one",
        "one",
        "#ARG",
        "$#arg",
        "$lightmap",
        "$half < 1",
        "$half <= 0.5",
        "2 > 1",
        "2 >= 2",
        "$one == 1",
        "$one != 2",
        "$one == 1 && $half == 0.5",
        "$one == 2 || $half == 0.5",
        "maxTextureSize >= 1024",
    ] {
        assert!(holds(condition), "{condition}");
    }
    for condition in [
        "0",
        "!1",
        "$missing",
        "#other",
        "$glsl",
        "$haveprogram",
        "1 < 1",
        "1 > 1",
        "1 == 2",
        "1 != 1",
        "1 ~ 1",
        "$one == 1 && $half == 1",
        "",
    ] {
        assert!(!holds(condition), "{condition}");
    }
}

// spec FTEMAT-3.5: a name before a key must be of its engine
#[test]
fn a_key_may_name_its_engine() {
    let diffuse = |line: &str| read(&format!("{{\n{line}\n}}")).images.diffuse;
    let wanted = Some(ImageUse::new("skin"));
    assert_eq!(diffuse("diffusemap skin"), wanted);
    assert_eq!(diffuse("fte_diffusemap skin"), wanted);
    assert_eq!(diffuse("doom3_diffusemap skin"), wanted);
    assert_eq!(diffuse("dp_diffusemap skin"), None);
    assert_eq!(diffuse("qer_diffusemap skin"), None);
    assert_eq!(read("{\nfte_cull none\n}").hidden, Hidden::Back);
    assert_eq!(read("{\ndp_camera\n}").sort, Sort::Portal);
}

// spec FTEMAT-3.6: what may be before the name of an image
#[test]
fn an_image_may_have_words_before_its_name() {
    let of = |word: &str| match pass(&format!("map {word}")).source {
        Source::Image(image) => image,
        _ => ImageUse::default(),
    };
    let target = of("$rt:$nearest:mine");
    assert_eq!(
        target,
        ImageUse {
            wrap: Wrap::Clamp,
            filter: Filter::Nearest,
            made: Made::ByDrawing,
            ..ImageUse::new("mine")
        }
    );
    assert_eq!(of("$rt:mine").filter, Filter::Linear);
    assert_eq!(of("$nearest:$rt:mine").filter, Filter::Nearest);
    assert_eq!(of("$premul:$clamp:a").alpha, Alpha::Multiplied);
    assert_eq!(of("$clamp:a").wrap, Wrap::Clamp);
    assert_eq!(of("$srgb:$cube:a").made, Made::OfSides);
    let clamped = pass("clampmap $nearest:a").source;
    let wanted = ImageUse {
        wrap: Wrap::Clamp,
        filter: Filter::Nearest,
        ..ImageUse::new("a")
    };
    assert_eq!(clamped, Source::Image(wanted));
}

// spec FTEMAT-4.1: a material has at most 16 passes
#[test]
fn a_material_has_at_most_sixteen_passes() {
    let of = |passes: usize| {
        read(&format!(
            "{{\n{}}}",
            "{\nmap a\nblendfunc add\n}\n".repeat(passes)
        ))
    };
    assert_eq!(of(16).passes.len(), 16);
    assert_eq!(of(17).passes.len(), 16);
}

// spec FTEMAT-4.2: the keys of a pass
#[test]
fn a_pass_says_how_it_is_drawn() {
    let plain = pass("map a");
    assert_eq!(plain.alpha, AlphaFrom::Opaque);
    assert_eq!(plain.place, PlaceFrom::Texture);
    assert_eq!(plain.blend, None);

    let wave = Wave {
        shape: Shape::Triangle,
        base: 1.0,
        size: 2.0,
        phase: 3.0,
        rate: 4.0,
    };
    for (line, color) in [
        ("identity", ColorFrom::White),
        ("identityLighting", ColorFrom::White),
        ("wave triangle 1 2 3 4", ColorFrom::Wave(wave)),
        ("oneMinusEntity", ColorFrom::EntityInverted),
        ("exactvertex", ColorFrom::Vertex),
        ("oneMinusVertex", ColorFrom::VertexInverted),
        ("lightingDiffuse", ColorFrom::Lighting),
        ("entitylighting", ColorFrom::EntityLighting),
        ("topcolor", ColorFrom::Shirt),
        ("bottomcolor", ColorFrom::Trousers),
        ("other", ColorFrom::Unsaid),
    ] {
        assert_eq!(
            pass(&format!("map a\nrgbgen {line}")).color,
            color,
            "{line}"
        );
    }
    for (line, alpha) in [
        ("vertex", AlphaFrom::Vertex),
        ("entity", AlphaFrom::Entity),
        ("wave triangle 1 2 3 4", AlphaFrom::Wave(wave)),
        ("lightingspecular", AlphaFrom::Specular),
        ("portal 100", AlphaFrom::Portal),
    ] {
        assert_eq!(
            pass(&format!("map a\nalphagen {line}")).alpha,
            alpha,
            "{line}"
        );
    }
    let ways = [Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 2.0, 0.0)];
    for (line, place) in [
        ("tcgen lightmap", PlaceFrom::Lightmap),
        ("tcgen environment", PlaceFrom::Environment),
        ("tcgen vector (1 0 0) (0 2 0)", PlaceFrom::Vectors(ways)),
        ("texgen normal", PlaceFrom::Normal),
        ("doom3_texgen skybox", PlaceFrom::View),
        ("envmap", PlaceFrom::Environment),
    ] {
        assert_eq!(pass(&format!("map a\n{line}")).place, place, "{line}");
    }
    let moves = pass(
        "map a\ntcmod rotate 90\ntcmod rotate 0\ntcmod scroll 1 2\ntcmod stretch triangle 1 2 3 4\n\
         tcmod transform 1 2 3 4 5 6\ntcmod turb 1 2 3 4\ntcmod page 4 2 0.5\nrscript_scale static 2, 3",
    );
    let wanted = [
        Moved::Turned(-0.25),
        Moved::Scrolled([1.0, 2.0]),
        Moved::Stretched(wave),
        Moved::Transformed([1.0, 2.0, 3.0, 4.0, 5.0, 6.0]),
        Moved::Stirred([1.0, 2.0, 3.0, 4.0]),
        Moved::Paged([4.0, 2.0, 0.5]),
        Moved::Scaled([2.0, 3.0]),
    ];
    assert_eq!(moves.moves, wanted);
    assert_eq!(
        pass(&format!("map a{}", "\ntcmod scroll 1 1".repeat(9)))
            .moves
            .len(),
        8
    );

    for (line, depth) in [
        ("depthfunc equal", DepthTest::Equal),
        ("depthfunc less", DepthTest::Closer),
        ("depthfunc greater", DepthTest::Further),
        ("nodepthtest", DepthTest::Always),
    ] {
        assert_eq!(pass(&format!("map a\n{line}")).depth, depth, "{line}");
    }
    for (line, test) in [
        ("alphafunc gt0", AlphaTest::Above0),
        ("alphafunc lt128", AlphaTest::Below128),
        ("alphafunc ge128", AlphaTest::From128),
        ("alphamask", AlphaTest::From128),
        ("alphatest 0.5", AlphaTest::From128),
        ("alphatest 0.25", AlphaTest::All),
    ] {
        assert_eq!(pass(&format!("map a\n{line}")).test, test, "{line}");
    }
    let frames = pass("animmap 5 a b");
    let images = vec![ImageUse::new("a"), ImageUse::new("b")];
    assert_eq!(frames.source, Source::Frames { rate: 5.0, images });
    let parts = pass("map a\nred 0.5\nblue 1\nalpha 0.25");
    assert_eq!(parts.color, ColorFrom::Constant([0.5, 0.0, 1.0]));
    assert_eq!(parts.alpha, AlphaFrom::Constant(0.25));
}

// spec FTEMAT-4.3: the corners' colour brings their alpha
#[test]
fn the_colour_of_the_corners_brings_their_alpha() {
    assert_eq!(pass("map a\nrgbgen vertex").alpha, AlphaFrom::Vertex);
    let said = pass("map a\nalphagen entity\nrgbgen vertex");
    assert_eq!(said.alpha, AlphaFrom::Entity);
}

// spec FTEMAT-4.4: the names of blendfunc, and its factors
// spec FTEMAT-4.5: one and zero write the depth
#[test]
fn a_pass_mixes_by_name_or_by_factors() {
    for (line, blend) in [
        ("blend", Blend::ALPHA),
        ("premul", Blend::MULTIPLIED),
        ("filter", Blend::FILTER),
        ("add", Blend::ADD),
        (
            "gl_dst_alpha src_color",
            Blend::of(Factor::TargetAlpha, Factor::SourceColor),
        ),
        ("src_color dst_color", Blend::ADD),
        ("nonsense nonsense", Blend::ADD),
        ("gl_one,gl_zero", Blend::ADD),
    ] {
        assert_eq!(
            pass(&format!("map a\nblendfunc {line}")).blend,
            Some(blend),
            "{line}"
        );
    }
    assert_eq!(pass("map a\nblendfunc add\nblendfunc replace").blend, None);
    let written = read("{\n{\nmap a\nblendfunc add\n}\n{\nmap b\nblendfunc one zero\n}\n}");
    assert_eq!(written.passes[0].write, DepthWrite::Leaves);
    assert_eq!(written.passes[1].write, DepthWrite::Writes);
}

// spec FTEMAT-4.6: Doom 3's passes for light are not drawn, and its image is the material's
#[test]
fn doom_3_s_stages_are_told_apart() {
    let material = read(
        "{\n{\nblend bumpmap\nmap bump\n}\n{\nblend diffusemap\nmap base\n}\n{\nblend specularmap\nmap shine\n}\n}",
    );
    assert_eq!(material.passes.len(), 1);
    assert_eq!(material.passes[0].source, image("base"));
    assert_eq!(material.images.diffuse, Some(ImageUse::new("base")));
}

// spec FTEMAT-4.11: `requires` leaves out the whole pass, wherever it stands
#[test]
fn a_pass_may_require_something() {
    let of = |script: &str| read(&format!("{{\n{script}\n{{\nmap z\n}}\n}}")).passes;
    for script in [
        "{\nmap a\nrequires 0\n}",
        "{\nrequires 0\nmap a\nnextbundle\nmap b\n}",
        "{\nmap a\nnextbundle\nmap b\nrequires 0\nnextbundle\nmap c\n}",
    ] {
        let passes = of(script);
        assert_eq!(passes.len(), 1, "{script}");
        assert_eq!(passes[0].source, image("z"), "{script}");
    }
    assert_eq!(of("{\nmap a\nrequires 1\nnextbundle\nmap b\n}").len(), 3);
}

// spec FTEMAT-4.7: what follows `nextbundle` is still of the first pass, but for its images
// spec FTEMAT-4.1: the bundles of a pass count too
#[test]
fn a_bundle_has_only_an_image() {
    let of = |lines: &str| read(&format!("{{\n{{\n{lines}\n}}\n}}")).passes;
    let passes = of("map a\nnextbundle\nmap b\ntcmod scale 2 2\nrgbgen entity");
    assert_eq!(passes[0].moves, [Moved::Scaled([2.0, 2.0])]);
    assert_eq!(passes[0].color, ColorFrom::Entity);
    assert_eq!(passes[1].color, ColorFrom::Unsaid);
    assert!(passes[1].moves.is_empty());

    let depths = |blend: &str| {
        let lines = format!("map a\ndepthfunc less\nnextbundle\nmap b\nblendfunc {blend}");
        let passes = of(&lines);
        passes.iter().map(|pass| pass.depth).collect::<Vec<_>>()
    };
    let equal = [DepthTest::Closer, DepthTest::Equal];
    assert_eq!(depths("replace"), equal);
    assert_eq!(depths("gl_one gl_zero"), equal);
    assert_eq!(depths("filter"), [DepthTest::Closer; 2]);
    assert_eq!(depths("gl_zero src_color"), [DepthTest::Closer; 2]);
    assert_eq!(depths("add"), [DepthTest::Closer]);
    assert_eq!(depths("blend"), [DepthTest::Closer]);

    let many = |bundles: usize| of(&format!("map a{}", "\nnextbundle\nmap b".repeat(bundles)));
    assert_eq!(many(15).len(), 16);
    assert!(many(16)[0].source == Source::Diffuse);
}

// spec FTEMAT-4.7: another bundle is multiplied with the one before
#[test]
fn a_bundle_is_a_pass_of_its_own() {
    let material = read("{\n{\nmap a\nnextbundle\nmap b\n}\n{\nmap c\nrequires 0\n}\n}");
    assert_eq!(material.passes.len(), 2);
    assert_eq!(material.passes[1].source, image("b"));
    assert_eq!(material.passes[1].blend, Some(Blend::FILTER));
    assert_eq!(material.passes[1].depth, DepthTest::Equal);
}

// spec FTEMAT-4.8: a block in a pass is ignored
#[test]
fn a_block_in_a_pass_is_ignored() {
    let material = read("{\n{\nmap a\n{ map b { map c } }\nrgbgen entity\n}\n{\nmap d\n}\n}");
    assert_eq!(material.passes.len(), 2);
    assert_eq!(material.passes[0].source, image("a"));
    assert_eq!(material.passes[0].color, ColorFrom::Entity);
}

// spec FTEMAT-5.1: a material without passes has one, unless nothing is to be seen
#[test]
fn a_material_without_a_pass_is_given_one() {
    assert_eq!(read("{\n}").passes, [Pass::of_diffuse()]);
    assert_eq!(read("{\nsurfaceparm nodraw\n}").kind, Kind::Nothing);
    for script in [
        "{\nsurfaceparm nodraw\n}",
        "{\nskyparms - - -\n}",
        "{\nportal\n}",
    ] {
        assert!(read(script).passes.is_empty(), "{script}");
    }
    assert_eq!(read("{\nskyparms - - -\n}").kind, Kind::Sky);
    let fog = read("{\nfogparms ( 1 1 1 ) 100\n}");
    assert_eq!((fog.kind, fog.passes.len()), (Kind::Fog, 0));
}

// spec FTEMAT-5.2: when a material is drawn
#[test]
fn the_passes_say_when_a_material_is_drawn() {
    for (script, sort) in [
        ("{\nmap $currentrender\n}", Sort::Nearest),
        ("polygonoffset\n{\nmap a\n}", Sort::Decal),
        ("decal_macro\n{\nmap a\n}", Sort::Decal),
        ("{\nmap a\n}", Sort::Opaque),
        ("{\nmap a\nalphafunc ge128\n}", Sort::SeeThrough),
        ("{\nmap a\nblendfunc add\n}", Sort::Additive),
        ("{\nmap a\nblendfunc blend\n}", Sort::Blend),
        ("{\nmap a\nblendfunc one zero\n}", Sort::Opaque),
        ("sort 6\n{\nmap a\n}", Sort::Banner),
        ("sort underwater\n{\nmap a\n}", Sort::Underwater),
        ("sort 99\n{\nmap a\n}", Sort::Opaque),
    ] {
        assert_eq!(read(&format!("{{\n{script}\n}}")).sort, sort, "{script}");
    }
}

// spec FTEMAT-5.3: a pass that replaces what is there writes the depth
#[test]
fn the_first_pass_writes_the_depth_when_no_pass_says() {
    let writes = |script: &str| read(script).passes[0].write;
    assert_eq!(writes("{\n{\nmap a\n}\n}"), DepthWrite::Writes);
    assert_eq!(
        writes("{\n{\nmap a\nblendfunc add\n}\n}"),
        DepthWrite::Leaves
    );
    assert_eq!(writes("{\n{\nmap a\nnodepth\n}\n}"), DepthWrite::Leaves);
}

// spec FTEMAT-5.4: the light of the map becomes that of the corners
#[test]
fn the_light_of_the_map_becomes_that_of_the_corners() {
    let lit = read("{\n{\nmap $lightmap\nrgbgen identity\n}\n{\nmap a\nblendfunc filter\n}\n}");
    assert_eq!(lit.passes.len(), 2);
    assert_eq!(lit.passes[0].source, image(ImageUse::WHITE));
    assert_eq!(lit.passes[0].color, ColorFrom::Vertex);
    let first = read("{\n{\nmap $lightmap\n}\n{\nmap a\nblendfunc filter\n}\n}");
    assert_eq!(first.passes.len(), 1);
    assert_eq!(first.passes[0].source, image("a"));
    assert_eq!(first.passes[0].blend, None);
    let alone = read("{\n{\nmap $lightmap\nblendfunc add\n}\n}");
    assert_eq!(alone.passes.len(), 1);
    assert_eq!(alone.passes[0].source, image(ImageUse::WHITE));
    assert_eq!(alone.passes[0].color, ColorFrom::Vertex);
    let corners = read("{\n{\nmap a\n}\n{\nmap b\nrgbgen vertex\n}\n{\nmap $lightmap\n}\n}");
    assert_eq!(corners.passes[0].source, image("b"));
    assert_eq!(corners.sort, Sort::Opaque);
}

// spec FTEMAT-6.1: images that are not here
#[test]
fn an_image_that_is_not_here_is_missing() {
    for name in [
        "$normalmap",
        "$gbuffer2",
        "$refraction",
        "$null",
        "$shadowmap",
    ] {
        assert_eq!(
            pass(&format!("map {name}")).source,
            Source::Missing,
            "{name}"
        );
    }
}

// spec FTEMAT-6.2: a video is black
#[test]
fn a_video_is_black() {
    assert_eq!(pass("videomap a.roq").color, ColorFrom::Constant([0.0; 3]));
}

// spec FTEMAT-6.3: a program is not run
#[test]
fn a_material_with_a_program_is_drawn_by_its_passes() {
    let own = read("{\nprogram\n{\nvoid main() { }\n}\n{\nmap a\n}\n}");
    assert_eq!(own.program.as_deref(), Some(""));
    assert_eq!(own.passes[0].source, image("a"));
    assert_eq!(own.passes[0].color, ColorFrom::Vertex);
    let named = read("{\nglslprogram water\nprogblendfunc add\n}");
    assert_eq!(named.program.as_deref(), Some("water"));
    assert_eq!(named.passes[0].source, Source::Diffuse);
    assert_eq!(named.passes[0].blend, Some(Blend::ADD));
    // Nuclide's `unlit` is its image alone.
    for (name, color) in [
        ("unlit", ColorFrom::White),
        ("unlit#MASK=0.5", ColorFrom::White),
        ("defaultwall", ColorFrom::Vertex),
    ] {
        let passes = read(&format!("{{\nprogram {name}\n}}")).passes;
        assert_eq!(passes[0].color, color, "{name}");
    }
    let late = read("{\nprogram water\n{\nmap a\n}\nprogblendfunc blend\n}");
    assert_eq!(late.passes[0].blend, Some(Blend::ALPHA));
    let early = |lines: &str| {
        let script =
            format!("{{\nprogram water\nprogblendfunc add\n{{\n{lines}\n}}\n{{\nmap b\n}}\n}}");
        let passes = read(&script).passes;
        passes.iter().map(|pass| pass.blend).collect::<Vec<_>>()
    };
    assert_eq!(early("map a"), [Some(Blend::ADD), None]);
    assert_eq!(
        early("map a\nblendfunc filter"),
        [Some(Blend::FILTER), None]
    );
}

// spec FTEMAT-4.9: the last of several images counts, unless the pass names a program
#[test]
fn a_pass_has_one_of_the_images_that_it_names() {
    let of = |lines| pass(lines).source;
    assert_eq!(of("map a\nmap b"), image("b"));
    assert_eq!(of("map a\nanimmap 1 b\nmap c"), image("c"));
    assert_eq!(
        of("map a\nmap $lightmap\nclampmap $nearest:a\nmap b"),
        image("b")
    );
    assert_eq!(of("program water\nmap a\nmap b"), image("a"));
    assert_eq!(of("map a\nprogram water\nmap b"), image("a"));
}

// spec FTEMAT-4.10: a pass of QFusion's shows the skin in the light of the corners
#[test]
fn a_pass_may_be_the_whole_material() {
    let of = |line: &str| {
        let material = read(&format!("{{\n{{\n{line}\nblendfunc add\n}}\n}}"));
        let pass = &material.passes[0];
        assert_eq!(pass.source, Source::Diffuse, "{line}");
        assert_eq!(pass.color, ColorFrom::Vertex, "{line}");
        assert_eq!(pass.blend, Some(Blend::ADD), "{line}");
        material.images.diffuse
    };
    assert_eq!(of("material a bumps shine"), Some(ImageUse::new("a")));
    assert_eq!(of("material a\nmap b"), Some(ImageUse::new("a")));
    assert_eq!(of("material - bumps"), None);
    assert_eq!(of("material"), None);
}
