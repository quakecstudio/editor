// SPDX-License-Identifier: GPL-3.0-or-later

//! The preview host's client (P3-26, #240): the server's messages read into the entity
//! slots, the client data and the sounds (`client`), the particle system (`particles`),
//! the view (`view`), and the scene the renderer draws (`scene`).
//!
//! Implements `docs/spec/engine/client.md` CLIENT-1 to CLIENT-7,
//! `docs/spec/engine/particles.md` PART-1 to PART-3 and `docs/spec/engine/view.md` VIEW-1
//! to VIEW-4, and the rerelease's wrapped centre prints, `docs/spec/engine/rerelease.md`
//! RRE-5.2 to RRE-5.4 (`word_wrap`).

mod class_colors;
mod client;
mod console;
mod devstats;
mod entity;
#[cfg(test)]
mod fitz_tests;
mod hud;
mod light;
mod menu;
mod message;
mod models;
mod particles;
mod scene;
mod screen;
#[cfg(test)]
mod tests;
mod view;
mod word_wrap;

pub use class_colors::ClassColors;
pub use client::{
    BE_ON, BarLayout, BarSettings, BarTexts, CLIENT_BEAM_MODELS, CLIENT_BEAM_STEP,
    CLIENT_BEAM_TIME, CLIENT_DEFAULT_VIEWHEIGHT, CLIENT_LERP_MAX_GAP, CLIENT_LERP_RESET_GAP,
    CLIENT_MAX_BEAMS, CLIENT_MAX_DLIGHTS, CLIENT_MAX_EDICTS, CLIENT_MAX_LIGHTSTYLES,
    CLIENT_MAX_MODELS, CLIENT_MAX_SCOREBOARD, CLIENT_MAX_SOUNDS, CLIENT_MAX_STATIC_ENTITIES,
    CLIENT_MAX_STATS, CLIENT_MAX_TEMP_ENTITIES, CLIENT_MAX_VISEDICTS, CLIENT_ROTATE_SPEED,
    CLIENT_SIGNONS, CLIENT_TELEPORT_DISTANCE, CLIENT_TENT_SOUNDS, Chunks, Client, ClientEffect,
    ClientLimits, DEMO_MAX_MESSAGE, DEMO_NO_ANGLES, DEMO_NO_TRACK, Demo, DemoError, DemoFrame,
    DemoFrameError, DemoMessage, DemoPace, DemoRecorder, DemoState, DemoTrack,
    DynamicLightSettings, EffectEntity, EffectEntityId, EffectRun, EffectSettings, Event,
    ExplosionSprite, ExtraLights, FlashWay, FteqwSettings, GameState, GameStateError, GameStateMut,
    GlowLight, H2_MAX_MODELS, H2_MAX_SOUNDS, H2_MAX_STATIC_ENTITIES, HEARD_KEPT, HeardLine,
    HeardSound, Hexen2, Hexen2Entity, Hud, IntermissionKind, IntermissionScreen, Intro,
    LightColors, LinkSettings, Looks, MissionPack, MissionPacks, ModelIndex, ParseError, PlayerNum,
    QW_MAX_EDICTS, QuakeWorld, QuakeWorldDemo, QuakeWorldSettings, Role, SKIN_HEIGHT, SKIN_WIDTH,
    SOUNDS_KEPT, Score, Scores, SentEntity, Shown, SkinFault, SkinPic, SoundRef, SoundStart, Stage,
    Standing, Stream, StreamKind, StreamOwner, StringLine, TrackSettings, UpdateError, Whose, stat,
};
pub use console::{
    CON_CURSOR_SPEED, CON_HISTORY, CON_MAX_LINE, CON_NUM_TIMES, CON_TEXTSIZE,
    CON_TEXTSIZE_QUAKESPASM, Connection, Console, ConsoleFont, ConsoleHold, ConsoleKey,
    ConsoleSpeed, InputLine, KeyDest, Typed,
};
pub use devstats::{DevCounts, DevStat, DevStats};
pub use entity::{
    Baseline, CLIENT_LERP_MOVE_TIME, CLIENT_LERP_SINGLE_POSE, Entity, Lerp, LerpFlags, LerpSettings,
};
pub use hud::{
    Anchor, Armor, Autocam, BAR_BUMP_HEIGHT, BAR_TOP_HEIGHT, BAR_TOTAL_HEIGHT, BarOutcome,
    BarPlayer, BarReading, BarState, BarValues, Board, CenterMode, CenterPrint, CenterWrap, Fade,
    Fraction, HUD_CENTER_LINE_LENGTH, HUD_FLASH_FRAMES, HUD_GAME_DEATHMATCH, HUD_ITEMS,
    HUD_LOW_AMMO, HUD_LOW_ARMOR, HUD_LOW_HEALTH, HUD_NUM_WIDTH, HUD_SBAR_HEIGHT, HUD_WEAPONS,
    Hexen2Bar, Hexen2Reading, Hexen2Screen, HudInput, HudItem, HudSwap, INVENTORY_SLOTS,
    InfoStrings, Inventory, Lasted, Layout, LmpX, NET_GRAPH_SIZE, PingRequest, Placed,
    PlayerReading, Printed, PuzzleNames, QuakeWorldBar, RRE_CENTER_WRAP_COLUMNS, Rows, Sbar,
    Showing, Story, TextBreaks, color_for_map, sort_frags,
};
pub use light::{LightColor, StyleColors, StyleScale, UNSET_STYLE_SCALE, light_point};
pub use menu::{
    BigFont, Grabbed, Hexen2Settings, MENU_BIGFONT, MENU_BIGFONT_OLD, MENU_BIGFONT_SIZES,
    MENU_BINDINGS, MENU_HELP_PAGES, MENU_HEXEN2_BINDINGS, MENU_HEXEN2_HELP, MENU_HEXEN2_PICTURES,
    MENU_SAVEGAMES, Menu, MenuEvent, MenuFrame, MenuGame, MenuKey, MenuSettings, MenuState,
    MouseLook, MusicType, SPECKS, SaveSlot, Speck, hexen2_save_comment, save_comment,
};
pub use message::Reader;
pub use models::{
    CLIENT_RAND_MAX, FrameInfo, ModelInfo, ModelKind, Models, Random, SYNCTYPE_RAND, flags,
};
pub use particles::hexen2::q_sqrt;
pub use particles::hexen2::{
    H2_FLAKE, H2_HAPPY_SNOW, H2_MAX_PARTICLES, H2_TRANSLUCENT, Hexen2Particle, Hexen2ParticleError,
    Hexen2ParticleType, Hexen2Particles, Hexen2Trail, SnowFlags, normalize_fast,
};
pub use particles::{
    PART_ABSOLUTE_MIN_PARTICLES, PART_ENTITY_PARTICLES, PART_GRAVITY, PART_GRAVITY_SCALE,
    PART_MAX_PARTICLES, PART_RAMP1, PART_RAMP2, PART_RAMP3, Particle, ParticleType, Particles,
    Trail, TrailSpacing,
};
pub use qc_edict::SoundEntity;
pub use qs_sim::protocol::{EntAlpha, EntScale};
pub use scene::{
    Animation, ClassSkin, DrawLooks, DynamicLight, EntitySlot, Glare, LightKind, Mixing, Paint,
    ParticleShade, ParticleSprite, ParticleTexture, PlayerTexture, PoseBlend, Scene, SceneEntity,
    SceneParticle, SkinSource, StyleRates, TextureUpload, WHITE_LIGHT, Wearing,
};
pub use screen::{Row, ScreenPic, ScreenSettings};
pub use view::{
    Body, Camera, Contents, CrossPixmap, Crosshair, CrosshairSettings, Damage, Dialect, Drift,
    DriftRules, Footing, HITS_KEPT, Hexen2View, Hit, IdleSettings, LcdSettings, Motion,
    QuakeWorldView, Refdef, RefdefBounds, Shift, Stereo, StereoEye, VIEW_NUM_CSHIFTS,
    VIEWSIZE_NO_BAR, ViewGame, ViewInput, ViewSettings, ViewSize, ViewState, Weapon, angledelta,
    gamma_table,
};
