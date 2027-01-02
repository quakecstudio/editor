// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/gl_rsurf.c, R_DrawWaterSurfaces

// The world's surfaces: lit (REND-1.7), turbulent (REND-2.2, REND-9.1) and sky (REND-2.3,
// REND-8.1); alias models (REND-4.8); sprites (REND-11.2); particles (PART-3.2); the fog over
// them all (REND-10.4); and the 2D layer: the view blend (VIEW-4.6), the status bar, the
// scoreboards and the centre print (HUD-1 to HUD-3).

// REND-2.2: the peak of `turbsin`, 8 sin(2πi/256), in `WinQuake/gl_warp_sin.h`.
// REND-13.14: the gamma and the contrast that leave the frame as it is, and an 8-bit frame's
// channels, 0 to 1.
const NO_GAMMA: f32 = 1.0;
const NO_CONTRAST: f32 = 1.0;
const CHANNEL_MAX: f32 = 1.0;
const HALF_SOLID: f32 = 0.5;
const CLEAR: f32 = 0.0;
const TURB_AMPLITUDE: f32 = 8.0;
// REND-2.2: `ot*0.125` and `os*0.125` in `EmitWaterPolys`: the coordinate's share of the
// ripple's angle, in radians per texel.
const TURB_FREQUENCY: f32 = 0.125;
// REND-2.2: `s *= (1.0/64)` in `EmitWaterPolys`: the texels a turbulent texture repeats over.
const TURB_TILE: f32 = 64.0;
// REND-2.7: a lightmap's coordinates are from this; a liquid drawn unlit has the mesh's
// `NO_LIGHTMAP`, -1, below it.
const LIGHTMAP_START: f32 = 0.0;
// REND-2.7: `view.look.z` above this under `r_litwater 1`.
const UNLIT: f32 = 0.0;
// REND-2.3: `dir[2] *= 3` in `EmitSkyPolys`, which "flatten[s] the sphere".
const SKY_FLATTEN: f32 = 3.0;
// REND-2.3: `length = 6*63/length` in `EmitSkyPolys`: the sky dome's radius in texels.
const SKY_RADIUS: f32 = 378.0;
// REND-2.3: `(1.0/128)` in `EmitSkyPolys`: the texels one sky layer repeats over.
const SKY_TILE: f32 = 128.0;
// REND-2.3: `speedscale = realtime*8` for the solid layer in `R_DrawSkyChain`.
const SKY_SOLID_SPEED: f32 = 8.0;
// REND-2.3: `speedscale = realtime*16` for the alpha layer in `R_DrawSkyChain`.
const SKY_ALPHA_SPEED: f32 = 16.0;
// REND-2.3: `speedscale -= (int)speedscale & ~127`: the scroll kept within one layer's 128
// texels, which keeps the coordinates small as time passes.
const SKY_SCROLL_WRAP: f32 = 128.0;
// The shortest distance the sky's direction is divided by, so a point at the eye divides by
// no zero; GLQuake never draws one.
const SKY_MIN_DISTANCE: f32 = 0.001;
// REND-8.2: `view.skybox.x` above this when the sky is a skybox.
const NO_SKYBOX: f32 = 0.0;
// REND-8.3: the skybox's layers, in `suf`'s order, which `skytexorder` picks by axis.
const SKY_RT: i32 = 0;
const SKY_BK: i32 = 1;
const SKY_LF: i32 = 2;
const SKY_FT: i32 = 3;
const SKY_UP: i32 = 4;
const SKY_DN: i32 = 5;
// REND-8.3: `Sky_EmitSkyBoxVertex`'s "convert from range [-1,1] to [0,1]", `(s+1)*0.5`.
const SKY_ST_OFFSET: f32 = 1.0;
const SKY_ST_SCALE: f32 = 0.5;
// REND-8.3: "avoid bilerp seam": `s * (w-1)/w + 0.5/w`, and `t = 1.0 - t`.
const SKY_TEXEL: f32 = 1.0;
const SKY_TEXEL_CENTRE: f32 = 0.5;
const SKY_T_FLIP: f32 = 1.0;
// REND-8.3: a component below this looks along its axis's negative side (`v[i] < 0`).
const SKY_NEGATIVE: f32 = 0.0;
// The skybox has no mipmaps.
const SKY_LEVEL: f32 = 0.0;
// REND-14.2: `depth.z` above this when a brush entity's alpha is its own, not the default.
const NO_OWN_ALPHA: f32 = 0.0;
// H2-22.14: `depth.w` at or above this is Hexen II's light given a brush entity's faces in place
// of their lightmaps; below it, the lightmaps.
const GIVEN_LIGHT: f32 = 0.0;
// Every surface is drawn opaque: the sky's alpha layer is blended in the shader (REND-2.3).
const OPAQUE: f32 = 1.0;
// The w of a position, which makes it a point the view matrix moves.
const POINT: f32 = 1.0;
// `glAlphaFunc(GL_GREATER, 0.666)` in `GL_Init`: a sprite's or a picture's texel is drawn
// only when its alpha is above this (REND-11.2).
const ALPHA_TEST: f32 = 0.666;
// REND-13.26: the world shader's "`if (UseAlphaTest && (result.a < 0.666)) discard;`"; only a
// fence texture has texels below 1.
const FENCE_ALPHA_TEST: f32 = 0.666;
// The 2D layer's clip space runs from -1 to 1 across the screen (`glOrtho`, HUD-1).
const CLIP_SPAN: f32 = 2.0;
const CLIP_START: f32 = -1.0;
// A 2D vertex's clip depth: everything in the layer is at one depth, in front.
const FLAT: f32 = 0.0;
// VIEW-6.9: `view.look.w`, the rows of the window a view is drawn on: every row, or with
// `lcd_x` the even rows for the first of two views and the odd rows for the second.
const ALL_ROWS: f32 = 0.0;
const ODD_ROWS: f32 = 2.0;
const ROW_PAIR: f32 = 2.0;
const ODD_ROW: f32 = 1.0;

// FTEMAT-8.2: which texels a pass of a material leaves out: none, those that are clear, those that
// are half solid or more, or those that are less.
override material_test: u32 = 0;
const TEST_NOT_CLEAR: u32 = 1;
const TEST_BELOW_HALF: u32 = 2;
const TEST_FROM_HALF: u32 = 3;
// FTEMAT-8.4: what colour fog gives a pass: its own, black, white, gray, or its own by the alpha.
override material_fog: u32 = 0;
const FOG_TO_BLACK: u32 = 1;
const FOG_TO_WHITE: u32 = 2;
const FOG_TO_GRAY: u32 = 3;
const FOG_BY_ALPHA: u32 = 4;
// What twice the product of a pass and what is there leaves as it is.
const GRAY: f32 = 0.5;

struct View {
    clip_from_world: mat4x4<f32>,
    // The eye's position, and the time in seconds.
    eye_time: vec4<f32>,
    // The fog's colour, and `GL_FOG_DENSITY`, the density over 64 (REND-10.4).
    fog: vec4<f32>,
    // The water alpha (REND-9.1), the fog's share of the sky (REND-8.1), and the 2D layer's
    // width and height in its own units (HUD-1).
    params: vec4<f32>,
    // 1 when the sky is a skybox, then its faces' width and height (REND-8.2).
    skybox: vec4<f32>,
    // What a lightmap texel is multiplied by: 2 with QuakeSpasm's overbright (REND-13.19), then
    // the gamma every fragment is raised to, 1 for none (REND-13.9), then 1 when lit water is
    // drawn lit, `r_litwater` (REND-2.7), then the rows the view is drawn on (VIEW-6.9).
    look: vec4<f32>,
    // The contrast every fragment is multiplied by before the gamma, 1 for none (REND-13.14).
    tone: vec4<f32>,
};

// VIEW-6.9: whether the fragment at `clip` is on a row this view leaves to the other.
fn off_rows(clip: vec4<f32>) -> bool {
    if view.look.w == ALL_ROWS {
        return false;
    }
    let odd = floor(clip.y) % ROW_PAIR == ODD_ROW;
    return odd != (view.look.w == ODD_ROWS);
}

// REND-13.14: QuakeSpasm's `GLSLGamma_GammaCorrect`, "`frag.rgb = frag.rgb * ContrastValue;`"
// then "`gl_FragColor = vec4(pow(frag.rgb, vec3(GammaValue)), 1.0);`" of the frame's 8-bit
// texel, here on each fragment as it is written.
fn corrected(colour: vec3<f32>) -> vec3<f32> {
    if view.look.y == NO_GAMMA && view.tone.x == NO_CONTRAST {
        return colour;
    }
    let frag = clamp(colour, vec3<f32>(), vec3<f32>(CHANNEL_MAX)) * view.tone.x;
    return pow(frag, vec3<f32>(view.look.y));
}

// REND-10.4: `GL_EXP2`, `1 - exp (-((density / 64) * z)^2)` of the fragment's distance from
// the eye, mixing its colour toward the fog's; with no fog the mix is 0.
fn fogged(colour: vec3<f32>, world: vec3<f32>) -> vec3<f32> {
    return mix(colour, view.fog.rgb, fog_share(world));
}

fn fog_share(world: vec3<f32>) -> f32 {
    let z = distance(world, view.eye_time.xyz);
    let exponent = view.fog.w * z;
    return OPAQUE - exp(-(exponent * exponent));
}

@group(0) @binding(0) var<uniform> view: View;
@group(0) @binding(1) var lightmap: texture_2d<f32>;
@group(0) @binding(2) var lightmap_sampler: sampler;
// The skybox's faces in `suf`'s order: rt, bk, lf, ft, up, dn (REND-8.2).
@group(0) @binding(3) var skybox: texture_2d_array<f32>;
// The skybox's filter, the texture mode's magnification (REND-13.18).
@group(0) @binding(4) var skybox_sampler: sampler;
@group(1) @binding(0) var surface: texture_2d<f32>;
@group(1) @binding(1) var surface_sampler: sampler;
// The sky's alpha layer; for any other surface or skin, its glow, black when it has none
// (REND-13.24).
@group(1) @binding(2) var second: texture_2d<f32>;
// The model's matrix: where a brush entity stands now (REND-1.9); the world's moves nothing.
// Then its depth bias in `depth.x`: Ironwail's `gl_Position.z += ZBIAS` for a brush entity
// (REND-1.16), 0 for the world, which only its lit faces take; its alpha in `depth.y` and
// whether it is its own in `depth.z` (REND-14.2); Hexen II's given light in `depth.w` (H2-22.14).
struct Model {
    matrix: mat4x4<f32>,
    depth: vec4<f32>,
};
@group(2) @binding(0) var<uniform> model: Model;

struct In {
    @location(0) position: vec3<f32>,
    @location(1) texture: vec2<f32>,
    @location(2) light: vec2<f32>,
};

struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) texture: vec2<f32>,
    @location(1) light: vec2<f32>,
    @location(2) world: vec3<f32>,
};

// A face's corner where its model stands (REND-1.9).
fn placed(input: In) -> Out {
    var out: Out;
    let world = model.matrix * vec4<f32>(input.position, POINT);
    out.clip = view.clip_from_world * world;
    out.texture = input.texture;
    out.light = input.light;
    out.world = world.xyz;
    return out;
}

// The water's and the sky's corners, which Ironwail's own vertex shaders draw without the
// z-fix's bias (REND-1.16).
@vertex
fn vertex(input: In) -> Out {
    return placed(input);
}

// A lit face's corner, its depth moved by the model's bias, as Ironwail's world vertex shader
// does "`if ((call.flags & CF_USE_POLYGON_OFFSET) != 0u) gl_Position.z += ZBIAS;`" (REND-1.16).
@vertex
fn lit_vertex(input: In) -> Out {
    var out = placed(input);
    out.clip.z = out.clip.z + model.depth.x;
    return out;
}

// REND-1.7: the texture's colour times the light, each channel by its own (REND-6).
@fragment
fn fragment(input: Out) -> @location(0) vec4<f32> {
    if off_rows(input.clip) {
        discard;
    }
    let colour = textureSample(surface, surface_sampler, input.texture);
    if colour.a < FENCE_ALPHA_TEST {
        discard;
    }
    var light = textureSample(lightmap, lightmap_sampler, input.light).rgb * view.look.x;
    // H2-22.14: "`glColor4f_fp(intensity, intensity, intensity, alpha_val)`" under
    // `GL_MODULATE`, with no lightmap.
    if (model.depth.w >= GIVEN_LIGHT) {
        light = vec3<f32>(model.depth.w);
    }
    // REND-13.24: "result += texture2D(FullbrightTex, ...)", then "clamp(result, 0.0, 1.0)".
    let glow = textureSample(second, surface_sampler, input.texture).rgb;
    let lit = clamp(colour.rgb * light + glow, vec3<f32>(0.0), vec3<f32>(1.0));
    // REND-14.2: a brush entity's alpha, blended in the alpha pass; 1 for any other model.
    return vec4<f32>(corrected(fogged(lit, input.world)), model.depth.y);
}

// REND-2.2: `(s + 8 sin(t*0.125 + realtime)) / 64`, and t the same way round; REND-2.7: lit
// water darkened by its lightmap as a lit face is (REND-1.7, REND-13.19), unlit water's light
// coordinates below 0.
fn liquid_colour(input: Out) -> vec3<f32> {
    let time = view.eye_time.w;
    let st = input.texture;
    let s = (st.x + TURB_AMPLITUDE * sin(st.y * TURB_FREQUENCY + time)) / TURB_TILE;
    let t = (st.y + TURB_AMPLITUDE * sin(st.x * TURB_FREQUENCY + time)) / TURB_TILE;
    var colour = textureSample(surface, surface_sampler, vec2<f32>(s, t)).rgb;
    let light = textureSample(lightmap, lightmap_sampler, input.light).rgb * view.look.x;
    if (input.light.x >= LIGHTMAP_START && view.look.z > UNLIT) {
        colour = clamp(colour * light, vec3<f32>(0.0), vec3<f32>(1.0));
    }
    // H2-22.14: a Hexen II brush entity's water is modulated by its given light.
    if (model.depth.w >= GIVEN_LIGHT) {
        colour = colour * model.depth.w;
    }
    return corrected(fogged(colour, input.world));
}

// REND-9.1: a liquid blended over the scene with the water alpha; REND-14.2:
// `GL_WaterAlphaForEntitySurface`, the entity's alpha unless it is the default, then the water's.
@fragment
fn turbulent(input: Out) -> @location(0) vec4<f32> {
    if off_rows(input.clip) {
        discard;
    }
    var alpha = view.params.x;
    if (model.depth.z > NO_OWN_ALPHA) {
        alpha = model.depth.y;
    }
    return vec4<f32>(liquid_colour(input), alpha);
}

// H2-22.14: a Hexen II liquid uHexen2 does not mark `SURF_TRANSLUCENT`, at "`glColor4f_fp
// (1,1,1,1)`" whatever `r_wateralpha` is; a brush entity's own alpha still (H2-22.14).
@fragment
fn liquid(input: Out) -> @location(0) vec4<f32> {
    if off_rows(input.clip) {
        discard;
    }
    var alpha = OPAQUE;
    if (model.depth.z > NO_OWN_ALPHA) {
        alpha = model.depth.y;
    }
    return vec4<f32>(liquid_colour(input), alpha);
}

// REND-2.3: the solid layer scrolling under the alpha layer, both seen from the eye, or
// REND-8.2: the skybox's face the eye looks through; REND-8.1: the fog's colour over it by
// its share of the sky.
@fragment
fn sky(input: Out) -> @location(0) vec4<f32> {
    if off_rows(input.clip) {
        discard;
    }
    if (view.skybox.x > NO_SKYBOX) {
        let colour = box_texel(input.world - view.eye_time.xyz);
        return vec4<f32>(corrected(mix(colour, view.fog.rgb, view.params.y)), OPAQUE);
    }
    var dir = input.world - view.eye_time.xyz;
    dir.z = dir.z * SKY_FLATTEN;
    let length = SKY_RADIUS / max(sqrt(dot(dir, dir)), SKY_MIN_DISTANCE);
    let flat = dir.xy * length;
    let time = view.eye_time.w;
    let solid = textureSample(surface, surface_sampler, sky_st(flat, time * SKY_SOLID_SPEED));
    let alpha = textureSample(second, surface_sampler, sky_st(flat, time * SKY_ALPHA_SPEED));
    let layers = mix(solid.rgb, alpha.rgb, alpha.a);
    return vec4<f32>(corrected(mix(layers, view.fog.rgb, view.params.y)), OPAQUE);
}

// REND-8.2: `Sky_ProjectPoly`'s face for the direction `v`, by its largest axis, and its
// `vec_to_st` coordinates from -1 to 1; then `Sky_EmitSkyBoxVertex`'s texture coordinates,
// moved half a texel in to "avoid bilerp seam", t upside down, from the face `skytexorder`
// gives.
fn box_texel(v: vec3<f32>) -> vec3<f32> {
    let av = abs(v);
    var layer = SKY_UP;
    var st = vec2<f32>(0.0);
    if (av.x > av.y && av.x > av.z) {
        if (v.x < SKY_NEGATIVE) {
            layer = SKY_LF;
            st = vec2<f32>(v.y, v.z) / -v.x;
        } else {
            layer = SKY_RT;
            st = vec2<f32>(-v.y, v.z) / v.x;
        }
    } else if (av.y > av.z && av.y > av.x) {
        if (v.y < SKY_NEGATIVE) {
            layer = SKY_FT;
            st = vec2<f32>(-v.x, v.z) / -v.y;
        } else {
            layer = SKY_BK;
            st = vec2<f32>(v.x, v.z) / v.y;
        }
    } else if (v.z < SKY_NEGATIVE) {
        layer = SKY_DN;
        st = vec2<f32>(-v.y, v.x) / -v.z;
    } else {
        layer = SKY_UP;
        st = vec2<f32>(-v.y, -v.x) / v.z;
    }
    let size = view.skybox.yz;
    let unit = (st + SKY_ST_OFFSET) * SKY_ST_SCALE;
    let inset = unit * (size - SKY_TEXEL) / size + SKY_TEXEL_CENTRE / size;
    let uv = vec2<f32>(inset.x, SKY_T_FLIP - inset.y);
    return textureSampleLevel(skybox, skybox_sampler, uv, layer, SKY_LEVEL).rgb;
}

// One sky layer's coordinates, `(speedscale + dir) / 128`, the scroll kept within 128 texels.
fn sky_st(flat: vec2<f32>, scroll: f32) -> vec2<f32> {
    let speedscale = scroll - floor(scroll / SKY_SCROLL_WRAP) * SKY_SCROLL_WRAP;
    return (vec2<f32>(speedscale) + flat) / SKY_TILE;
}

struct AliasIn {
    @location(0) position: vec3<f32>,
    @location(1) texture: vec2<f32>,
    @location(2) shade: vec3<f32>,
    // REND-14.2: the entity's alpha, 1 for opaque.
    @location(3) alpha: f32,
};

struct AliasOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) texture: vec2<f32>,
    // Interpolated across the triangle, `glShadeModel (GL_SMOOTH)` (REND-4.8).
    @location(1) shade: vec3<f32>,
    @location(2) world: vec3<f32>,
    @location(3) alpha: f32,
};

@vertex
fn alias_vertex(input: AliasIn) -> AliasOut {
    var out: AliasOut;
    out.clip = view.clip_from_world * vec4<f32>(input.position, POINT);
    out.texture = input.texture;
    out.shade = input.shade;
    out.world = input.position;
    out.alpha = input.alpha;
    return out;
}

// REND-4.8: the skin's colour times the vertex's shade, `GL_MODULATE`; REND-13.21: in
// QuakeSpasm's look the shade is coloured and already doubled by `gl_overbright_models`.
@fragment
fn alias_fragment(input: AliasOut) -> @location(0) vec4<f32> {
    if off_rows(input.clip) {
        discard;
    }
    let colour = textureSample(surface, surface_sampler, input.texture);
    // REND-13.24: a skin's glow, black for one with none.
    let glow = textureSample(second, surface_sampler, input.texture).rgb;
    let lit = clamp(colour.rgb * input.shade + glow, vec3<f32>(0.0), vec3<f32>(1.0));
    // REND-14.2: "glColor4f(1,1,1,entalpha)", blended in the alpha pass.
    return vec4<f32>(corrected(fogged(lit, input.world)), input.alpha);
}

// H2-22.7: a Hexen II model blended by its skin's alpha under `GL_MODULATE` times
// `model_constant_alpha`.
@fragment
fn alias_texture_fragment(input: AliasOut) -> @location(0) vec4<f32> {
    if off_rows(input.clip) {
        discard;
    }
    let colour = textureSample(surface, surface_sampler, input.texture);
    let lit = clamp(colour.rgb * input.shade, vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(corrected(fogged(lit, input.world)), colour.a * input.alpha);
}

// H2-22.7: an `EF_SPECIAL_TRANS` model, "`model_constant_alpha = 1.0f`": its skin's alpha, which
// the inverted blend keeps of what is behind.
@fragment
fn alias_inverted_fragment(input: AliasOut) -> @location(0) vec4<f32> {
    if off_rows(input.clip) {
        discard;
    }
    let colour = textureSample(surface, surface_sampler, input.texture);
    let lit = clamp(colour.rgb * input.shade, vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(corrected(fogged(lit, input.world)), colour.a);
}

fn is_left_out(drawn: vec4<f32>) -> bool {
    switch material_test {
        case TEST_NOT_CLEAR: { return drawn.a <= CLEAR; }
        case TEST_BELOW_HALF: { return drawn.a >= HALF_SOLID; }
        case TEST_FROM_HALF: { return drawn.a < HALF_SOLID; }
        default: { return false; }
    }
}

// The pass `drawn` in so much fog, corrected. What is there has been corrected, so the colour that
// changes nothing of it is none to correct.
fn in_fog(drawn: vec4<f32>, share: f32) -> vec3<f32> {
    var unseen: vec3<f32>;
    switch material_fog {
        case FOG_TO_BLACK: { unseen = vec3<f32>(0.0); }
        case FOG_TO_WHITE: { unseen = vec3<f32>(1.0); }
        case FOG_TO_GRAY: { unseen = vec3<f32>(GRAY); }
        case FOG_BY_ALPHA: { unseen = corrected(view.fog.rgb) * drawn.a; }
        default: { return corrected(mix(drawn.rgb, view.fog.rgb, share)); }
    }
    return mix(corrected(drawn.rgb), unseen, share);
}

// FTEMAT-8.1: a pass of a material, its image times the colour of its corners.
@fragment
fn material_fragment(input: AliasOut) -> @location(0) vec4<f32> {
    if off_rows(input.clip) {
        discard;
    }
    let texel = textureSample(surface, surface_sampler, input.texture);
    let all = vec4<f32>(1.0);
    let drawn = clamp(texel * vec4<f32>(input.shade, input.alpha), vec4<f32>(0.0), all);
    if is_left_out(drawn) {
        discard;
    }
    return vec4<f32>(in_fog(drawn, fog_share(input.world)), drawn.a);
}

struct SpriteIn {
    @location(0) position: vec3<f32>,
    @location(1) texture: vec2<f32>,
    @location(2) alpha: f32,
};

struct SpriteOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) texture: vec2<f32>,
    @location(1) world: vec3<f32>,
    @location(2) alpha: f32,
};

@vertex
fn sprite_vertex(input: SpriteIn) -> SpriteOut {
    var out: SpriteOut;
    out.clip = view.clip_from_world * vec4<f32>(input.position, POINT);
    out.texture = input.texture;
    out.world = input.position;
    out.alpha = input.alpha;
    return out;
}

// REND-11.2: the frame's texel, its transparent texels cut by the alpha test.
@fragment
fn sprite_fragment(input: SpriteOut) -> @location(0) vec4<f32> {
    if off_rows(input.clip) {
        discard;
    }
    let colour = textureSample(surface, surface_sampler, input.texture);
    if colour.a <= ALPHA_TEST {
        discard;
    }
    return vec4<f32>(corrected(fogged(colour.rgb, input.world)), OPAQUE);
}

// H2-22.4: a Hexen II sprite, with no alpha test ("`glDisable_fp(GL_ALPHA_TEST)`" in
// `R_SetupGL`), blended by its texel's alpha times "`glColor4f_fp (1.0f, 1.0f, 1.0f,
// r_wateralpha.value)`" under `GL_MODULATE` for a `DRF_TRANSLUCENT` one, 1 for another.
@fragment
fn sprite_blended_fragment(input: SpriteOut) -> @location(0) vec4<f32> {
    if off_rows(input.clip) {
        discard;
    }
    let colour = textureSample(surface, surface_sampler, input.texture);
    return vec4<f32>(corrected(fogged(colour.rgb, input.world)), colour.a * input.alpha);
}

struct ParticleIn {
    @location(0) position: vec3<f32>,
    @location(1) texture: vec2<f32>,
    @location(2) colour: vec4<f32>,
};

struct ParticleOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) texture: vec2<f32>,
    @location(1) colour: vec4<f32>,
    @location(2) world: vec3<f32>,
};

@vertex
fn particle_vertex(input: ParticleIn) -> ParticleOut {
    var out: ParticleOut;
    out.clip = view.clip_from_world * vec4<f32>(input.position, POINT);
    out.texture = input.texture;
    out.colour = input.colour;
    out.world = input.position;
    return out;
}

// PART-3.2: the particle's colour through the particle texture, `GL_MODULATE`, blended.
@fragment
fn particle_fragment(input: ParticleOut) -> @location(0) vec4<f32> {
    if off_rows(input.clip) {
        discard;
    }
    let texel = textureSample(surface, surface_sampler, input.texture);
    return vec4<f32>(corrected(fogged(input.colour.rgb * texel.rgb, input.world)), input.colour.a * texel.a);
}

struct GlowIn {
    @location(0) position: vec3<f32>,
    @location(1) colour: vec3<f32>,
};

struct GlowOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) colour: vec3<f32>,
};

@vertex
fn glow_vertex(input: GlowIn) -> GlowOut {
    var out: GlowOut;
    out.clip = view.clip_from_world * vec4<f32>(input.position, POINT);
    out.colour = input.colour;
    return out;
}

// H2-22.11: a glow's colour, smooth from its centre to its black rim, added over the frame
// ("`glBlendFunc_fp (GL_ONE, GL_ONE)`", untextured).
@fragment
fn glow_fragment(input: GlowOut) -> @location(0) vec4<f32> {
    if off_rows(input.clip) {
        discard;
    }
    return vec4<f32>(corrected(input.colour), OPAQUE);
}

struct FlatIn {
    @location(0) position: vec2<f32>,
    @location(1) texture: vec2<f32>,
    @location(2) colour: vec4<f32>,
};

struct FlatOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) texture: vec2<f32>,
    @location(1) colour: vec4<f32>,
};

// HUD-1: `glOrtho (0, vid.width, vid.height, 0, ...)`: the layer's units from the top left.
@vertex
fn flat_vertex(input: FlatIn) -> FlatOut {
    var out: FlatOut;
    let x = CLIP_START + input.position.x / view.params.z * CLIP_SPAN;
    let y = -(CLIP_START + input.position.y / view.params.w * CLIP_SPAN);
    out.clip = vec4<f32>(x, y, FLAT, POINT);
    out.texture = input.texture;
    out.colour = input.colour;
    return out;
}

// A picture or a character: its texel times the colour, transparent texels cut by the alpha
// test `GL_Set2D` turns on (HUD-1).
@fragment
fn flat_fragment(input: FlatOut) -> @location(0) vec4<f32> {
    let texel = textureSample(surface, surface_sampler, input.texture) * input.colour;
    if texel.a <= ALPHA_TEST {
        discard;
    }
    return vec4<f32>(corrected(texel.rgb), texel.a);
}

// A blend over the screen: the view blend (VIEW-4.6) and `Draw_FadeScreen`, with no alpha
// test.
@fragment
fn blend_fragment(input: FlatOut) -> @location(0) vec4<f32> {
    let texel = textureSample(surface, surface_sampler, input.texture) * input.colour;
    return vec4<f32>(corrected(texel.rgb), texel.a);
}
