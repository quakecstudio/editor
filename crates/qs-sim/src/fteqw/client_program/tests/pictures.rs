// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! The pictures and the text that a program draws on the screen.

#![expect(
    clippy::panic,
    reason = "test code: a drawing of another kind fails the test"
)]

use std::rc::Rc;

use qc_builtins::fte::funstring::Drawn;

use super::super::{
    ClientDevices, Devices, Drawing, Font, Image, ImageFormat, Mixing, PlacedGlyph, Polygons, Rect,
    Shape, Text, Vertex,
};
use super::{Client, Spec};

const BUILTINS: &str = "
float drawfont;
vector drawfontscale;
float(vector pos, vector size, float flags, string text) drawtextfield = #0;
void(float width, vector pos1, vector pos2, vector rgb, float alpha, optional float flag) drawline = #315;
float(string name) iscachedpic = #316;
string(string name, optional float flags) precache_pic = #317;
int(string name, int w, int h, void *data, optional int size, optional int format) r_uploadimage = #0;
int*(string name, __out int w, __out int h, __out int format) r_readimage = #0;
vector(string name) drawgetimagesize = #318;
void(string name) freepic = #319;
float(vector pos, float c, vector size, vector rgb, float alpha, optional float flag) drawcharacter = #320;
float(vector pos, string text, vector size, vector rgb, float alpha, optional float flag) drawrawstring = #321;
float(vector pos, string pic, vector size, vector rgb, float alpha, optional float flag) drawpic = #322;
float(vector pos, vector size, vector rgb, float alpha, optional float flag) drawfill = #323;
void(float x, float y, float w, float h) drawsetcliparea = #324;
void() drawresetcliparea = #325;
void(vector pos, string text, vector size, ...) drawstring = #326;
float(string text, float colours, optional vector size) stringwidth = #327;
void(vector pos, vector size, string pic, vector from, vector part, vector rgb, float alpha, optional float flag) drawsubpic = #328;
void(vector pivot, string pic, vector size, vector hot, float angle, vector rgb, float alpha, optional float flag) drawrotpic_dp = #329;
void(vector pivot, vector mins, vector maxs, string pic, vector rgb, float alpha, float angle) drawrotpic = #0;
void(vector pivot, vector mins, vector maxs, string pic, vector from, vector part, vector rgb, vector more) drawrotsubpic = #0;
float(string s) findfont = #356;
float(string name, string face, string sizes, float slot) loadfont = #357;
void(string texture, optional float flags, optional float is2d) R_BeginPolygon = #306;
void(vector org, vector st, vector rgb, float alpha) R_PolygonVertex = #307;
void() R_EndPolygon = #308;
void*(int size) memalloc = #0;
";

/// A client that has one picture and one shader, and whose letters are half as wide as high.
struct Shown;

impl Devices for Shown {
    fn picture_size(&self, name: &[u8]) -> Option<[i32; 2]> {
        (name == b"gfx/a.lmp").then_some([24, 16])
    }

    fn has_shader(&self, name: &[u8]) -> bool {
        name == b"known"
    }

    fn image(&self, _name: &[u8], file: &[u8]) -> Option<Image> {
        let pixels = file.strip_prefix(b"image")?.to_vec();
        Some(Image {
            format: ImageFormat::R8,
            width: 2,
            height: 1,
            pixels,
        })
    }

    fn glyph_width(&self, font: &Font, glyph: Drawn) -> i32 {
        let half = font.height.div_euclid(2);
        // The letter W is as wide as it is high.
        if glyph.code == u32::from(b'W') {
            font.height
        } else {
            half
        }
    }
}

fn started(source: &str, spec: Spec<'_>) -> Client {
    let source = format!("{BUILTINS}{source}");
    let mut client = Spec {
        source: &source,
        devices: ClientDevices::new(Rc::new(Shown)),
        ..spec
    }
    .start();
    client.printed();
    client.program.take_asked();
    client
}

/// What `body` draws and prints as the program draws the view.
fn with(body: &str, spec: Spec<'_>) -> (Vec<Drawing>, String) {
    let source = format!("void(float w, float h) CSQC_UpdateView = {{ {body} }};");
    let mut client = started(&source, spec);
    let is_drawn = client.with(|program, progs, lent| program.draw_view(progs, lent));
    assert!(is_drawn.unwrap());
    (client.program.take_asked().drawings, client.printed())
}

fn printed(body: &str) -> String {
    with(body, Spec::default()).1
}

fn drawn(body: &str) -> Vec<Drawing> {
    with(body, Spec::default()).0
}

/// The only polygons that `body` draws.
fn polygons(body: &str) -> Polygons {
    match <[Drawing; 1]>::try_from(drawn(body)).unwrap() {
        [Drawing::Polygons(polygons)] => polygons,
        [other] => panic!("{other:?}"),
    }
}

/// The only text that `body` draws.
fn text_with(body: &str, spec: Spec<'_>) -> Text {
    let texts = with(body, spec).0.into_iter();
    let mut texts = texts.filter_map(|drawing| match drawing {
        Drawing::Text(text) => Some(text),
        _ => None,
    });
    let text = texts.next().unwrap();
    assert!(texts.next().is_none());
    text
}

fn text(body: &str) -> Text {
    text_with(body, Spec::default())
}

/// The letters of a text, with the place of each.
fn letters(text: &Text) -> Vec<(char, [f32; 2])> {
    let letter = |glyph: &PlacedGlyph| {
        let code = char::from_u32(glyph.glyph.code).unwrap();
        (code, glyph.corner)
    };
    text.glyphs.iter().map(letter).collect()
}

fn written(text: &Text) -> String {
    letters(text)
        .into_iter()
        .map(|(letter, _)| letter)
        .collect()
}

/// The place of each corner, and where it is in the picture.
fn corners(polygons: &Polygons) -> Vec<([f32; 2], [f32; 2])> {
    let corner = |vertex: &Vertex| ([vertex.place.x(), vertex.place.y()], vertex.texture);
    polygons.vertices.iter().map(corner).collect()
}

fn assert_near(found: &[([f32; 2], [f32; 2])], places: &[[f32; 2]]) {
    assert_eq!(found.len(), places.len());
    for (([x, y], _), [right_x, right_y]) in found.iter().zip(places) {
        let is_near = (x - right_x).abs() < 0.001 && (y - right_y).abs() < 0.001;
        assert!(is_near, "{found:?} {places:?}");
    }
}

// spec CSM-21.1: a picture's flags add it to what is there, or leave that to its shader
#[test]
fn a_picture_is_mixed_as_its_flags_say() {
    let of = |flags: i32| {
        let body = format!("drawfill('1 2', '3 4', '0.1 0.2 0.3', 0.5, {flags});");
        polygons(&body)
    };
    assert_eq!(of(1).style.mixing, Mixing::Added);
    assert_eq!(of(5).style.mixing, Mixing::Added);
    for flags in [0, 2, 3] {
        assert_eq!(of(flags).style.mixing, Mixing::Shaders);
    }
    let filled = of(0);
    assert!(filled.style.shader.is_empty());
    assert_eq!(filled.vertices[0].color, [0.1, 0.2, 0.3, 0.5]);
    assert_near(
        &corners(&filled),
        &[[1.0, 2.0], [4.0, 2.0], [4.0, 6.0], [1.0, 6.0]],
    );
}

// spec CSM-21.1: a program that draws while no frame is drawn is warned once
#[test]
fn a_program_that_draws_between_frames_is_warned() {
    const WARNING: &str = "Detected attempt to draw to framebuffer where framebuffer is not valid";
    let mut client = started(
        "void(string s) GameCommand = { drawfill('0 0', '1 1', '1 1 1', 1);
            drawfill('0 0', '1 1', '1 1 1', 1); };
         void(vector size, float scores) CSQC_DrawHud = { drawfill('0 0', '1 1', '1 1 1', 1); };",
        Spec::default(),
    );
    let warned = client.command();
    assert_eq!(warned.matches(WARNING).count(), 1, "{warned}");
    let drawn = client.with(|program, progs, lent| {
        use super::super::{HudFunction, Scores};
        program.draw_hud(progs, lent, (HudFunction::Bar, Scores::Hidden))
    });
    assert!(drawn.unwrap());
    assert!(!client.printed().contains(WARNING));
    assert_eq!(client.command().matches(WARNING).count(), 1);
}

// spec CSM-21.2: a picture is drawn at a place and a size, and one side below 0 turns it over
#[test]
fn a_picture_with_a_size_below_0_is_turned_over() {
    let plain = polygons("drawpic('10 20', \"gfx/a.lmp\", '30 40', '1 1 1', 1);");
    assert_eq!(plain.style.shader, b"gfx/a.lmp");
    assert_eq!(plain.shape, Shape::Triangles);
    assert_eq!(plain.indices, [0, 1, 2, 0, 2, 3]);
    assert_eq!(
        corners(&plain),
        [
            ([10.0, 20.0], [0.0, 0.0]),
            ([40.0, 20.0], [1.0, 0.0]),
            ([40.0, 60.0], [1.0, 1.0]),
            ([10.0, 60.0], [0.0, 1.0]),
        ]
    );
    let turned = corners(&polygons(
        "drawpic('10 20', \"gfx/a.lmp\", '-30 40', '1 1 1', 1);",
    ));
    // The corner of the picture that is at a place is found from any of the four.
    assert!(turned.contains(&([10.0, 20.0], [0.0, 0.0])));
    assert!(turned.contains(&([-20.0, 60.0], [1.0, 1.0])));
}

// spec CSM-21.2: `drawpic` gives 0 and draws `no_texture` for a texture that the program did not make
#[test]
fn a_texture_that_is_not_there_is_drawn_as_none() {
    let body = "print(ftos(drawpic('0 0', \"x:y\", '1 1', '1 1 1', 1)),
        ftos(drawpic('0 0', \"nothing\", '1 1', '1 1 1', 1)));";
    let (drawings, printed) = with(body, Spec::default());
    assert_eq!(printed, "01");
    let names: Vec<_> = drawings
        .into_iter()
        .map(|drawing| match drawing {
            Drawing::Polygons(polygons) => polygons.style.shader,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(names, [&b"no_texture"[..], b"nothing"]);
}

// spec CSM-21.3: a part of a picture, and pictures turned about a point
#[test]
fn a_picture_is_drawn_in_part_and_turned() {
    let part = polygons("drawsubpic('0 0', '8 8', \"p\", '0.25 0.5', '0.5 0.25', '1 1 1', 1);");
    let places: Vec<_> = corners(&part).into_iter().map(|(_, at)| at).collect();
    assert_eq!(
        places,
        [[0.25, 0.5], [0.75, 0.5], [0.75, 0.75], [0.25, 0.75]]
    );

    // A quarter of a turn takes what is right of the point to below it.
    let quarter = [[102.0, 49.0], [102.0, 53.0], [94.0, 53.0], [94.0, 49.0]];
    let turned = polygons("drawrotpic('100 50', '-1 -2', '3 6', \"p\", '1 1 1', 1, 90);");
    assert_near(&corners(&turned), &quarter);
    let other =
        "drawrotsubpic('100 50', '-1 -2', '3 6', \"p\", '0.5 0', '0.5 1', '1 0 0', '0.5 90 1');";
    let other = polygons(other);
    assert_near(&corners(&other), &quarter);
    assert_eq!(other.vertices[0].texture, [0.5, 0.0]);
    assert_eq!(other.vertices[0].color, [1.0, 0.0, 0.0, 0.5]);
    assert_eq!(other.style.mixing, Mixing::Added);

    let hot = polygons("drawrotpic_dp('100 50', \"p\", '8 6', '2 1', 0, '1 1 1', 1);");
    assert_near(
        &corners(&hot),
        &[[102.0, 51.0], [106.0, 51.0], [106.0, 55.0], [102.0, 55.0]],
    );
}

// spec CSM-21.4: what is drawn after `drawsetcliparea` is seen in that part of the screen
#[test]
fn a_program_limits_where_it_draws() {
    let drawings = drawn(
        "drawfill('0 0', '1 1', '1 1 1', 1); drawsetcliparea(1, 2, 3, 4);
         drawfill('0 0', '1 1', '1 1 1', 1); drawresetcliparea();",
    );
    let area = Rect {
        corner: [1.0, 2.0],
        size: [3.0, 4.0],
    };
    assert!(matches!(
        &*drawings,
        [
            Drawing::Polygons(_),
            Drawing::Clip(Some(clip)),
            Drawing::Polygons(_),
            Drawing::Clip(None),
        ] if *clip == area
    ));
}

// spec CSM-21.5: a line is drawn between two places, whatever its width
#[test]
fn a_line_has_two_ends() {
    let line = polygons("drawline(5, '1 2 3', '4 5 6', '1 0 0', 0.5);");
    assert_eq!(line.shape, Shape::Lines);
    assert_near(&corners(&line), &[[1.0, 2.0], [4.0, 5.0]]);
    assert_eq!(line.vertices[1].color, [1.0, 0.0, 0.0, 0.5]);
}

// spec CSM-21.6: pictures of one kind are drawn together, and the program's own polygons are not
// drawn with them
#[test]
fn pictures_that_are_alike_are_drawn_together() {
    let two = "drawpic('0 0', \"p\", '1 1', '1 1 1', 1); drawpic('5 0', \"p\", '1 1', '1 1 1', 1);";
    let together = polygons(two);
    assert_eq!(together.vertices.len(), 8);
    assert_eq!(together.indices[6..], [4, 5, 6, 4, 6, 7]);

    let own = "R_BeginPolygon(\"p\", 1024, 1); R_PolygonVertex('0 0', '0 0', '1 1 1', 1);
        R_PolygonVertex('1 0', '0 0', '1 1 1', 1); R_PolygonVertex('1 1', '0 0', '1 1 1', 1);
        R_EndPolygon();";
    assert_eq!(drawn(&format!("{own}{two}")).len(), 2);
}

// spec CSM-21.7: a picture is known once it has been asked for, and only `PRECACHE_PIC_TEST` says
// that it is not there
#[test]
fn a_program_asks_for_pictures() {
    let body = "print(ftos(iscachedpic(\"known\")), ftos(iscachedpic(\"b\")));
        print(\"<\", precache_pic(\"b\"), \">\", ftos(iscachedpic(\"b\")));
        print(\"<\", precache_pic(\"c\", 512), \"><\", precache_pic(\"gfx/a.lmp\", 512), \">\");
        print(sprintf(\" %v %v\", drawgetimagesize(\"gfx/a.lmp\"), drawgetimagesize(\"c\")));
        freepic(\"b\"); print(ftos(iscachedpic(\"b\")));";
    assert_eq!(printed(body), "10<b>1<><gfx/a.lmp> 24 16 0 0 0 01");
    let spec = Spec {
        settings: &[("pr_precachepic_slow", "1")],
        ..Spec::default()
    };
    let slow = with("print(\"<\", precache_pic(\"c\"), \">\");", spec);
    assert_eq!(slow.1, "<>");
}

// spec CSM-21.8: `r_uploadimage` makes a picture of the program's pixels
#[test]
fn a_program_makes_a_picture() {
    let body = "int *p = memalloc(64); p[0] = 0x04030201i; p[1] = 0x08070605i;
        print(sprintf(\"%i \", r_uploadimage(\"mine:1\", 2i, 1i, p)));
        print(sprintf(\"%i \", r_uploadimage(\"mine:1\", 2i, 2i, p, 4i, 7i)));
        print(sprintf(\"%i \", r_uploadimage(\"mine:2\", 2i, 2i, p, 5i, 7i)));
        print(sprintf(\"%i \", r_uploadimage(\"mine:2\", 2i, 2i, p, 4i, 99i)));
        print(sprintf(\"%v\", drawgetimagesize(\"mine:1\")));";
    let (drawings, printed) = with(body, Spec::default());
    assert_eq!(printed, "1 1 0 0 2 2 0");
    let image = |format, height, pixels: &[u8]| Image {
        format,
        width: 2,
        height,
        pixels: pixels.to_vec(),
    };
    let name = b"mine:1".to_vec();
    assert_eq!(
        drawings,
        [
            Drawing::Image(
                name.clone(),
                image(ImageFormat::Rgba8, 1, &[1, 2, 3, 4, 5, 6, 7, 8])
            ),
            Drawing::Image(name, image(ImageFormat::R8, 2, &[1, 2, 3, 4])),
        ]
    );
}

// spec CSM-21.8: a size that is too large, and pixels that are not there, end the program's run
#[test]
fn pixels_that_are_not_there_are_refused() {
    for (call, message) in [
        (
            "r_uploadimage(\"a\", 16385i, 1i, memalloc(4))",
            "dimensions are out of range",
        ),
        (
            "r_uploadimage(\"a\", -1i, 1i, memalloc(4))",
            "dimensions are out of range",
        ),
        ("r_uploadimage(\"a\", 1i, 1i, (void*)0i)", "invalid source"),
    ] {
        let source = format!("void(float w, float h) CSQC_UpdateView = {{ {call}; }};");
        let mut client = started(&source, Spec::default());
        let failed = client.with(|program, progs, lent| program.draw_view(progs, lent));
        let failed = failed.unwrap_err().to_string();
        assert!(failed.contains(message), "{failed}");
    }
}

// spec CSM-21.9: `r_readimage` gives the pixels of a file and says how they are written
#[test]
fn a_program_reads_an_image() {
    let spec = Spec {
        files: vec![("a.png", b"image\x01\x02\x03\x04".to_vec())],
        ..Spec::default()
    };
    let body = "int x, y, f; int *p = r_readimage(\"a.png\", x, y, f);
        print(sprintf(\"%i %i %i %i, \", x, y, f, p[0]));
        int *none = r_readimage(\"b.png\", x, y, f);
        print(sprintf(\"%i %i %i %i\", (int)none, x, y, f));";
    assert_eq!(with(body, spec).1, "2 1 7 67305985, 0 0 0 0");
}

// spec CSM-22.1: each letter goes after the one before, from a whole pixel on
// spec CSM-22.4: marks in the text are not drawn, and give its letters their colours
#[test]
fn a_text_is_laid_out() {
    let text = text("drawstring('10.3 20.9', \"^1ab^7c\", '16 8', '1 0.5 0', 0.25, 1);");
    assert_eq!(text.font.height, 16);
    assert_eq!(text.scale, [1.0, 0.5]);
    assert_eq!(text.color, [1.0, 0.5, 0.0, 0.25]);
    assert_eq!(text.mixing, Mixing::Added);
    // A letter has 8 of the font's 16 pixels, and a unit of the screen has 2 pixels.
    assert_eq!(
        letters(&text),
        [
            ('a', [10.0, 20.5]),
            ('b', [18.0, 20.5]),
            ('c', [26.0, 20.5])
        ]
    );
    let [first, _, last] = &*text.glyphs else {
        panic!("{text:?}");
    };
    assert_ne!(first.glyph.colour(), last.glyph.colour());
    assert_eq!(last.glyph.colour(), [1.0; 3]);
}

// spec CSM-22.4: a new line goes down by the font's height, and stays where the last one ended
#[test]
fn a_new_line_does_not_go_back() {
    let text = text("drawstring('0 0', \"a\\nb\\rc\", '8 8', 0.5);");
    assert_eq!(text.color, [1.0, 1.0, 1.0, 0.5]);
    assert_eq!(
        letters(&text),
        [('a', [0.0, 0.0]), ('b', [4.0, 8.0]), ('c', [0.0, 8.0])]
    );
}

// spec CSM-22.5: how wide a text is, with its marks or without, and as DarkPlaces counts
#[test]
fn a_program_measures_a_text() {
    let body = "print(sprintf(\"%g %g %g %g\", stringwidth(\"^1ab\", 1, '8 8'),
        stringwidth(\"^1ab\", 0, '8 8'), stringwidth(\"ab\", 1, '16 8'), stringwidth(\"ab\", 1)));
        print(sprintf(\" %g %g\", stringwidth(\"\\t\", 1, '8 8'), stringwidth(\"a\\tb\", 1, '8 8')));";
    assert_eq!(printed(body), "8 16 16 1 32 36");
}

// spec CSM-22.6: a character by its number, which is one of Quake's when it is not plain text
#[test]
fn a_single_character_is_drawn() {
    let code = |call: &str, spec| {
        let text = text_with(call, spec);
        text.glyphs[0].glyph.code
    };
    let call = |number: &str| format!("drawcharacter('0 0', {number}, '8 8', '1 1 1', 1);");
    assert_eq!(code(&call("65"), Spec::default()), 65);
    assert_eq!(code(&call("200"), Spec::default()), 0xe0c8);
    let as_is = "drawcharacter('0 0', 200, '8 8', '1 1 1', 1, 4);";
    assert_eq!(code(as_is, Spec::default()), 200);
    let unicode = Spec {
        settings: &[("com_parseutf8", "1")],
        ..Spec::default()
    };
    assert_eq!(code(&call("200"), unicode), 200);
    let none = "print(ftos(drawcharacter('0 0', 0, '8 8', '1 1 1', 1)));";
    let (drawings, printed) = with(none, Spec::default());
    assert!(drawings.is_empty());
    assert_eq!(printed, "-1");
}

// spec CSM-22.6: `drawrawstring` draws the marks too
#[test]
fn a_raw_text_keeps_its_marks() {
    let text = text("drawrawstring('0 0', \"^1a\", '8 8', '1 1 1', 1);");
    assert_eq!(written(&text), "^1a");
}

// spec CSM-22.2: `loadfont` gives a font a number, by its name, its file or a free place
#[test]
fn a_font_has_a_number() {
    let body = "print(ftos(findfont(\"big\")), \" \", ftos(loadfont(\"big\", \"cour\", \"16\", -1)));
        print(\" \", ftos(findfont(\"BIG\")), \" \", ftos(loadfont(\"Big\", \"cour\", \"32\", -1)));
        print(\" \", ftos(loadfont(\"\", \"COUR\", \"8\", -1)), \" \", ftos(loadfont(\"\", \"b\", \"8\", -1)));
        print(\" \", ftos(loadfont(\"x\", \"c\", \"8\", 5)), \" \", ftos(loadfont(\"y\", \"c\", \"8\", 32)));";
    assert_eq!(printed(body), "0 31 32 31 31 30 5 0");
}

// spec CSM-22.2: a font's sizes, its scale and its outline
// spec CSM-22.3: the font that `drawfont` says is drawn at its nearest size
#[test]
fn a_font_is_drawn_at_its_nearest_size() {
    let of = |sizes: &str, size: &str| {
        let body = format!(
            "drawfont = loadfont(\"f\", \"cour\", \"{sizes}\", 3);
             drawstring('0 0', \"a\", '{size} {size}', 1);"
        );
        text(&body)
    };
    let nearest = |size| of("12 0 20", size).font.height;
    // Twice as many pixels as units.
    assert_eq!(nearest("8"), 24);
    assert_eq!(nearest("16"), 24);
    assert_eq!(nearest("17"), 40);
    assert_eq!(nearest("90"), 40);
    let marked = of("scale=2 blur=3 voffset=1 outline=4 16", "16");
    assert_eq!(*marked.font.face, *b"cour");
    assert_eq!((marked.font.outline, marked.font.height), (4, 32));
    assert_eq!(marked.scale, [1.0, 1.0]);
    // The highest font has 128 pixels.
    assert_eq!(of("100", "100").font.height, 128);

    let plain = text("drawfont = 7; drawstring('0 0', \"a\", '8 8', 1);");
    assert!(plain.font.face.is_empty());
    assert_eq!(plain.font.height, 16);
    let doubled = text("drawfontscale = '2 3'; drawstring('0 0', \"a\", '8 8', 1);");
    assert_eq!(doubled.scale, [1.0, 1.5]);
}

/// A text field that is 40 units wide: 10 letters of the plain font.
fn field(flags: i32, words: &str) -> (Text, String) {
    let body = format!("print(ftos(drawtextfield('0 0', '40 100', {flags}, \"{words}\")));");
    (text(&body), printed(&body))
}

/// The lines of a text: where each starts, and what it says.
fn lines(text: &Text) -> Vec<([f32; 2], String)> {
    let mut lines: Vec<([f32; 2], String)> = Vec::new();
    for (letter, [x, y]) in letters(text) {
        match lines.last_mut() {
            Some(([_, last], line)) if (*last - y).abs() < 0.001 => line.push(letter),
            _ => lines.push(([x, y], letter.to_string())),
        }
    }
    lines
}

fn line(x: f32, y: f32, text: &str) -> ([f32; 2], String) {
    ([x, y], text.to_owned())
}

// spec CSM-22.7: a field's text is cut into lines between words, and a long word where it must be
#[test]
fn a_field_has_lines() {
    let (text, count) = field(3, "one two three\\nfour");
    assert_eq!(count, "3");
    assert_eq!(
        lines(&text),
        [
            line(0.0, 0.0, "one two"),
            line(0.0, 8.0, "three"),
            line(0.0, 16.0, "four")
        ]
    );
    let (text, count) = field(3, "abcdefghijklm");
    assert_eq!(count, "2");
    assert_eq!(
        lines(&text),
        [line(0.0, 0.0, "abcdefghij"), line(0.0, 8.0, "klm")]
    );
    // 32 leaves a line as long as it is.
    let (text, count) = field(3 + 32, "abcdefghijklm");
    assert_eq!((lines(&text).len(), &*count), (1, "1"));
}

// spec CSM-22.8: the flags say where in the field the text is
#[test]
fn a_field_has_its_text_at_a_side() {
    let place = |flags| {
        let (text, _) = field(flags, "ab");
        letters(&text)[0].1
    };
    assert_eq!(place(1 + 2), [0.0, 0.0]);
    assert_eq!(place(4 + 2), [32.0, 0.0]);
    assert_eq!(place(2), [16.0, 0.0]);
    assert_eq!(place(1 + 8), [0.0, 92.0]);
    let [_, low] = place(1 + 65536);
    let [_, small] = place(1);
    let (long, _) = field(1, "a\\nb\\nc\\nd\\ne\\nf");
    let [_, middle] = letters(&long)[0].1;
    // Six lines are 48 high, and are in the middle of 100.
    assert_eq!(middle, 26.0);
    // One line is above the middle, or below it with that flag.
    assert!(small < 46.0 && low > 46.0, "{small} {low}");
}

// spec CSM-22.8: 16 puts a plaque behind the text, a plain one when there are no pictures for it
#[test]
fn a_field_has_a_plaque() {
    let drawings = drawn("drawtextfield('0 0', '80 100', 16 + 3, \"ab\");");
    let [Drawing::Polygons(plaque), Drawing::Text(text)] = &*drawings else {
        panic!("{drawings:?}");
    };
    assert_near(
        &corners(plaque),
        &[[8.0, -8.0], [72.0, -8.0], [72.0, 16.0], [8.0, 16.0]],
    );
    assert_eq!(letters(text)[0].1, [16.0, 0.0]);
    let none = with(
        "print(ftos(drawtextfield('0 0', '31 100', 16, \"ab\")));",
        Spec::default(),
    );
    assert_eq!(none, (Vec::new(), "0".to_owned()));
}

// spec CSM-22.8: 262144 types the text, of which a program sees only the cursor
#[test]
fn a_typed_field_shows_its_cursor() {
    let at = |now| {
        let mut spec = Spec::default();
        spec.frame.now = now;
        with("drawtextfield('0 0', '40 100', 262147, \"ab\");", spec).0
    };
    assert!(at(10.0).is_empty());
    let shown = at(10.25);
    let [Drawing::Text(text)] = &*shown else {
        panic!("{shown:?}");
    };
    assert_eq!(text.glyphs[0].glyph.code, 0xe00b);
}

// spec CSM-22.9: the link that the mouse is over has a line under it
#[test]
fn a_link_under_the_mouse_is_underlined() {
    let at = |place: [f32; 2]| {
        let mut spec = Spec::default();
        spec.frame.mouse.place = place;
        let body = "drawtextfield('0 0', '80 100', 3, \"ab^[cd\\\\url\\\\x^]ef\");";
        with(body, spec).0
    };
    let drawings = at([10.0, 4.0]);
    let [Drawing::Polygons(under), Drawing::Text(_)] = &*drawings else {
        panic!("{drawings:?}");
    };
    assert_near(
        &corners(under),
        &[[8.0, 7.0], [16.0, 7.0], [16.0, 8.0], [8.0, 8.0]],
    );
    for beside in [[4.0, 4.0], [20.0, 4.0], [10.0, 12.0]] {
        assert_eq!(at(beside).len(), 1, "{beside:?}");
    }
}
