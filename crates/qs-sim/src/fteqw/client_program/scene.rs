// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_csqc.c, CopyCSQCEdictToEntity, PF_cs_makestatic, PF_R_AddEntity, PF_R_AddEntityLighting, PF_R_RemoveEntity, PF_R_AddDecal, PF_R_AddEntityMask
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/view.c, V_EditExternalModels

//! What a client's program has its client draw: scenes of the game with the entities that the
//! program added to them (CSM-18).

use std::rc::Rc;

use qc_builtins::fte::Function;
use qc_edict::EdictNumber;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::{float_to_int, int_to_float};
use qs_mdl::animated::{AnimatedModel, BoneMatrix, FrameState};
use qs_units::Vec3;

use super::dynamic_lights::{DynamicLight, DynamicLights};
use super::effects::Effect;
use super::frame::ClothesColor;
use super::pictures::Image;
use super::polygons::Polygons;
use super::side::Flavour;
use super::skins::SkinFile;
use super::text::Text;
use super::view::{Rect, TextureSlot, View};
use crate::angle_vectors;
use crate::builtins::{PARM3, PARM4, PARM5};
use crate::fteqw::animations::ModelFile;
use crate::fteqw::map::MapCall;
use crate::fteqw::physics::After;
use crate::fteqw::skeletons::Shown;
use crate::server::ServerCall;

/// One thing that the client draws for its program. They are drawn in the program's order.
#[derive(Clone, Debug, PartialEq)]
pub enum Drawing {
    Scene(Box<Scene>),
    /// Polygons on the screen.
    Polygons(Polygons),
    Text(Text),
    /// What is drawn next is seen only in this part of the screen, `None` for all of it.
    Clip(Option<Rect>),
    /// The picture of this name is this image from now on.
    Image(Vec<u8>, Image),
    /// What is drawn next goes to, or is read from, another texture.
    Texture(TextureUse),
    /// `R_RemapShader`: the shader of the first name looks like that of the second from now on, whose
    /// time is this much later.
    Remap(Vec<u8>, Vec<u8>, f32),
}

/// How the pixels of a texture are read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextureFilter {
    Nearest,
    Linear,
}

/// A texture that the program has made, to be drawn to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextureSize {
    /// The number that a program has for the kind of its pixels: 1 for 8 bits of each colour.
    pub format: i32,
    pub size: [i32; 2],
    pub filter: TextureFilter,
}

/// A texture that the view uses from now on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextureUse {
    pub slot: TextureSlot,
    /// Empty for the screen, or for none.
    pub name: Vec<u8>,
    /// How to make it, when the call says.
    pub made: Option<TextureSize>,
}

/// `csqc_dp_lastwas3d`: what the program drew last, which one for DarkPlaces has its polygons go
/// by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum DrawnLast {
    #[default]
    Flat,
    Scene,
}

/// A shader that the program has asked for by its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shader {
    pub name: Vec<u8>,
    /// What the shader does when the game has none of its name.
    pub script: Option<Vec<u8>>,
}

/// The ways in which an entity is drawn, `RF_` flags.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DrawnAs(u32);

impl DrawnAs {
    /// Seen only in mirrors and by other views than its own.
    pub const EXTERNAL: Self = Self(1);
    /// A thing in the player's hand, which moves with the view.
    pub const WEAPON: Self = Self(1 << 1);
    /// A weapon that does not move as the player walks.
    pub const STEADY: Self = Self(1 << 2);
    /// Not seen in mirrors.
    pub const FIRST_PERSON: Self = Self(1 << 3);
    /// Drawn as if it were nearer than it is.
    pub const NEAR: Self = Self(1 << 4);
    /// Seen through walls.
    pub const THROUGH_WALLS: Self = Self(1 << 5);
    pub const ADDED: Self = Self(1 << 6);
    pub const NO_SHADOW: Self = Self(1 << 7);
    pub const FULL_BRIGHT: Self = Self(1 << 8);

    #[must_use]
    pub const fn has(self, flag: Self) -> bool {
        self.0 & flag.0 != 0
    }

    #[must_use]
    pub const fn with(self, flag: Self) -> Self {
        Self(self.0 | flag.0)
    }

    #[must_use]
    pub const fn without(self, flag: Self) -> Self {
        Self(self.0 & !flag.0)
    }
}

/// Bits of `renderflags`, `CSQCRF_`, and what each does.
pub(super) const RENDER_FLAGS: [(i32, DrawnAs); 6] = [
    (1, DrawnAs::NEAR.with(DrawnAs::WEAPON)),
    (1 << 1, DrawnAs::EXTERNAL),
    (1 << 2, DrawnAs::NEAR),
    (1 << 3, DrawnAs::ADDED),
    (1 << 5, DrawnAs::NO_SHADOW),
    (1 << 10, DrawnAs::FIRST_PERSON),
];
/// `CSQCRF_USEAXIS`: turned as `v_forward`, `v_right` and `v_up` say.
const USES_DIRECTIONS: i32 = 1 << 4;

/// Bits of `effects`, and what each does.
const EFFECTS: [(i32, DrawnAs); 4] = [
    (1 << 9, DrawnAs::FULL_BRIGHT),
    (1 << 5, DrawnAs::ADDED),
    (1 << 12, DrawnAs::NO_SHADOW),
    (1 << 13, DrawnAs::THROUGH_WALLS),
];
/// `DPEF_NOGUNBOB`.
const STEADY_WEAPON: i32 = 1 << 8;

/// The light on an entity, when the program says what it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lighting {
    /// Where the light comes from.
    pub direction: Vec3,
    /// The light in the middle between the lit side and the other, and how far each is from it.
    pub average: Vec3,
    pub range: Vec3,
}

/// `entity_t`: an entity of the program's as it is drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawnEntity {
    /// `keynum`: the server's number of the entity that this one shows, or the program's own number
    /// of it, below 0.
    pub key: i32,
    pub model: i32,
    pub model_name: String,
    pub origin: Vec3,
    /// `oldorigin`: where a beam ends, less the one of the entity's `enemy`.
    pub old_origin: Vec3,
    pub angles: [f32; 3],
    /// Forward, left and up.
    pub axes: [Vec3; 3],
    pub scale: f32,
    pub drawn_as: DrawnAs,
    pub shown: Shown,
    /// The player whose skin it has.
    pub player: Option<usize>,
    pub shirt: ClothesColor,
    pub trousers: ClothesColor,
    /// `colormod`, when it has one.
    pub tint: Option<Vec3>,
    /// From 0, which is not seen, to 1.
    pub alpha: f32,
    pub glow: Vec3,
    /// Hexen II's `drawflags` and `abslight`.
    pub draw_flags: i32,
    pub own_light: i32,
    pub skin: i32,
    /// How far each point of the model is moved out.
    pub fatness: f32,
    /// What is drawn in place of the model's own shaders.
    pub shader: Option<Rc<Shader>>,
    pub custom_skin: Option<Rc<SkinFile>>,
    pub lighting: Option<Lighting>,
}

impl DrawnEntity {
    /// `CL_NewTempEntity`: a model as it is, which none of the server's entities has.
    #[must_use]
    pub fn of_model(name: &str, origin: Vec3, angles: [f32; 3], axes: [Vec3; 3]) -> Self {
        Self {
            key: 0,
            model: 0,
            model_name: name.to_owned(),
            origin,
            old_origin: origin,
            angles,
            axes,
            scale: 1.0,
            drawn_as: DrawnAs::default(),
            shown: Shown::of(FrameState::default()),
            player: None,
            shirt: ClothesColor::SHIRT,
            trousers: ClothesColor::TROUSERS,
            tint: None,
            alpha: 1.0,
            glow: Vec3::ZERO,
            draw_flags: 0,
            own_light: 0,
            skin: 0,
            fatness: 0.0,
            shader: None,
            custom_skin: None,
            lighting: None,
        }
    }
}

/// An entity that stays where it is for as long as the map does.
#[derive(Clone, Debug, PartialEq)]
pub struct StaticEntity {
    pub drawn: DrawnEntity,
    /// `light_lev`, `color`, `pflags` and `style`: the light that it gives.
    pub light_level: f32,
    pub light_color: Vec3,
    pub light_flags: i32,
    pub light_style: i32,
}

/// The engine's own things, which `addentities` adds together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EnginesOwn {
    /// The players and the other entities that the server sent, but for those `without`, which the
    /// program draws itself.
    Entities { without: Vec<EdictNumber> },
    /// The weapon in the player's hand.
    Weapon,
    /// Projectiles, beams and other effects.
    Effects,
}

/// A step in putting the things of a scene together. The steps are taken in their order.
#[derive(Clone, Debug, PartialEq)]
pub enum ScenePart {
    Engines(EnginesOwn),
    Own(Box<DrawnEntity>),
    /// The engine's things before this lose the entity of this number.
    Without(EdictNumber),
    /// The engine's things before this are seen by the entity of this number: its own body only
    /// shows in mirrors, that of any other always does, and the weapon goes.
    SeenBy(i32),
}

/// A mark on the walls.
#[derive(Clone, Debug, PartialEq)]
pub struct Decal {
    pub shader: Vec<u8>,
    pub place: Vec3,
    /// Out of the wall, and to the side. Each is 1 divided by the size of the mark that way.
    pub up: Vec3,
    pub side: Vec3,
    pub color: Vec3,
    pub alpha: f32,
}

/// What a scene has, until the program clears it.
#[derive(Clone, Debug, Default)]
pub(super) struct SceneParts {
    parts: Vec<ScenePart>,
    pub(super) polygons: Vec<Polygons>,
    decals: Vec<Decal>,
}

/// A view of the game, with what is in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    pub view: View,
    pub parts: Vec<ScenePart>,
    /// Polygons in the map.
    pub polygons: Vec<Polygons>,
    pub decals: Vec<Decal>,
    /// The program's own lights.
    pub lights: Vec<DynamicLight>,
}

impl SceneParts {
    /// `CL_ClearEntityLists`.
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(super) fn seen_from(&self, view: &View, lights: &DynamicLights) -> Scene {
        Scene {
            view: view.clone(),
            parts: self.parts.clone(),
            polygons: self.polygons.clone(),
            decals: self.decals.clone(),
            lights: lights.lit(),
        }
    }

    /// `V_EditExternalModels` (CSM-18.7): the scene is seen by entity `viewer`, 0 for by none.
    pub(super) fn see_as(&mut self, viewer: i32) {
        self.parts.retain_mut(|part| match part {
            ScenePart::Own(drawn) => {
                drawn.drawn_as = if drawn.key == viewer && viewer != 0 {
                    drawn.drawn_as.with(DrawnAs::EXTERNAL)
                } else {
                    drawn.drawn_as.without(DrawnAs::EXTERNAL)
                };
                !drawn.drawn_as.has(DrawnAs::WEAPON)
            }
            ScenePart::Engines(_) | ScenePart::Without(_) | ScenePart::SeenBy(_) => true,
        });
        self.parts.push(ScenePart::SeenBy(viewer));
    }

    /// Takes the entities of number `key` out again.
    fn take_out(&mut self, key: i32) {
        self.parts
            .retain(|part| !matches!(part, ScenePart::Own(drawn) if drawn.key == key));
        if let Some(number) = usize::try_from(key).ok().filter(|number| *number != 0) {
            self.parts
                .push(ScenePart::Without(EdictNumber::new(number)));
        }
    }
}

/// `MASK_DELTA` and `MASK_STDVIEWMODEL`: the bits of `addentities` that also add the engine's own.
const ENGINES_ENTITIES: i32 = 1;
const ENGINES_WEAPON: i32 = 2;

impl MapCall<'_, '_, '_> {
    /// Answers `function` when it is one that adds to a scene; `None` when it is another's.
    pub(super) fn client_scene(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::RAddEntity => self.addentity(),
            Function::RAddEntityLighting => self.addentity_lighting(),
            Function::RAddEntityMask => self.addentities(),
            Function::RRemoveEntity => self.removeentity(),
            Function::RAddDecal => self.adddecal(),
            Function::CsMakestatic => self.stay_for_good(),
            Function::Shaderforname => self.shaderforname(),
            _ => return None,
        })
    }

    /// The entity to draw, `None` for one that is not there, which the program is told.
    fn drawable(&mut self) -> Result<Option<usize>, RunError> {
        let n = self.entity(0)?;
        let is_there = n != 0 && !self.call().is_free(EdictNumber::new(n));
        if !is_there {
            self.world()
                .deprecate("Tried drawing a free/removed/world entity\n");
        }
        Ok(is_there.then_some(n))
    }

    fn addentity(&mut self) -> Result<(), RunError> {
        let Some(n) = self.drawable()? else {
            return Ok(());
        };
        self.world().add_drawn(n, None)
    }

    fn addentity_lighting(&mut self) -> Result<(), RunError> {
        let Some(n) = self.drawable()? else {
            return Ok(());
        };
        let lighting = Lighting {
            direction: self.point(1)?,
            average: self.point(2)?,
            range: self.point(PARM3)?,
        };
        self.world().add_drawn(n, Some(lighting))
    }

    /// `PF_R_RemoveEntity` (CSM-18.6).
    fn removeentity(&mut self) -> Result<(), RunError> {
        let Some(n) = self.drawable()? else {
            return Ok(());
        };
        let mut world = self.world();
        let key = world.key_of(n);
        world.side().scene.take_out(key);
        Ok(())
    }

    /// `PF_R_AddEntityMask` (CSM-18.5).
    fn addentities(&mut self) -> Result<(), RunError> {
        let mask = self.int_of(0)?;
        let mut world = self.world();
        let has = |bit: i32| mask & bit != 0;
        let engines = |part: EnginesOwn| ScenePart::Engines(part);
        if has(ENGINES_ENTITIES) {
            let without = world.keeping_self(|world| world.follow_entities())?;
            let parts = &mut world.side().scene.parts;
            parts.push(engines(EnginesOwn::Entities { without }));
        }
        world.keeping_self(|world| world.add_masked(mask))?;
        let parts = &mut world.side().scene.parts;
        if has(ENGINES_WEAPON) {
            parts.push(engines(EnginesOwn::Weapon));
        }
        if has(ENGINES_ENTITIES) {
            parts.push(engines(EnginesOwn::Effects));
        }
        Ok(())
    }

    fn adddecal(&mut self) -> Result<(), RunError> {
        let decal = Decal {
            shader: self.text(0)?,
            place: self.point(1)?,
            up: self.point(2)?,
            side: self.point(PARM3)?,
            color: self.point(PARM4)?,
            alpha: self.number_of(PARM5)?,
        };
        let mut world = self.world();
        world.end_polygons();
        world.side().scene.decals.push(decal);
        Ok(())
    }

    /// `PF_cs_makestatic` (CSM-18.8).
    fn stay_for_good(&mut self) -> Result<(), RunError> {
        let n = self.entity(0)?;
        let mut world = self.world();
        if let Some(drawn) = world.drawn(n)? {
            let entity = StaticEntity {
                drawn,
                light_level: world.extra(n, "light_lev"),
                light_color: world.extra_vector(n, "color"),
                light_flags: float_to_int(world.extra(n, "pflags")),
                light_style: float_to_int(world.extra(n, "style")),
            };
            world.show_effect(Effect::StaticEntity(Box::new(entity)));
        }
        self.remove("Unable to remove the world.\n")
    }

    /// `PF_shaderforname` (CSM-18.4).
    fn shaderforname(&mut self) -> Result<(), RunError> {
        let name = self.text(0)?;
        let script = self.text_from(1)?;
        let mut world = self.world();
        let shaders = &mut world.side().shaders;
        let known = shaders.iter().position(|shader| shader.name == name);
        let place = known.unwrap_or_else(|| {
            shaders.push(Rc::new(Shader {
                name,
                script: Some(script).filter(|script| !script.is_empty()),
            }));
            shaders.len().saturating_sub(1)
        });
        let number = i32::try_from(place.saturating_add(1)).unwrap_or(0);
        self.give(int_to_float(number))
    }
}

impl ServerCall<'_, '_, '_> {
    /// `keynum`: what an entity is known as in a scene.
    fn key_of(&self, n: usize) -> i32 {
        let shows = float_to_int(self.extra(n, "entnum"));
        if shows != 0 && self.extra_raw(n, "camera_transform") == 0 {
            shows
        } else {
            i32::try_from(n).map_or(i32::MIN, i32::saturating_neg)
        }
    }

    fn add_drawn(&mut self, n: usize, lighting: Option<Lighting>) -> Result<(), RunError> {
        if let Some(drawn) = self.drawn(n)? {
            self.add_own(DrawnEntity { lighting, ..drawn });
        }
        Ok(())
    }

    pub(super) fn add_own(&mut self, drawn: DrawnEntity) {
        let parts = &mut self.side().scene.parts;
        parts.push(ScenePart::Own(Box::new(drawn)));
    }

    /// The part of `addentities` that adds the program's own entities.
    fn add_masked(&mut self, mask: i32) -> Result<(), RunError> {
        let flavour = self.side().flavour;
        // Entities that the program makes meanwhile are added the next time.
        let count = self.vm.machine_view().edicts().num_edicts();
        for n in 1..count {
            if self.is_free(n) {
                continue;
            }
            let is_asked = |world: &Self| float_to_int(world.extra(n, "drawmask")) & mask != 0;
            match flavour {
                Flavour::Fte => {
                    if !is_asked(self) || !self.is_drawn_after_predraw(n)? {
                        continue;
                    }
                }
                Flavour::DarkPlaces => {
                    if self.function(n, "think") != 0 && self.think(n)? == After::Gone {
                        continue;
                    }
                    self.is_drawn_after_predraw(n)?;
                    if self.is_free(n) || !is_asked(self) {
                        continue;
                    }
                }
            }
            self.add_drawn(n, None)?;
        }
        Ok(())
    }

    /// Runs the entity's `predraw`; whether the entity is still there and to be drawn.
    fn is_drawn_after_predraw(&mut self, n: usize) -> Result<bool, RunError> {
        let predraw = self.extra_raw(n, "predraw");
        if predraw == 0 {
            return Ok(true);
        }
        let value = self.value_of(n);
        self.set_global("self", Slot::from_i32(value));
        self.run(predraw)?;
        Ok(!self.is_free(n) && self.returned().as_f32() == 0.0)
    }

    /// `CopyCSQCEdictToEntity`: how entity `n` is drawn, `None` when it has no model
    /// (CSM-18.1 to CSM-18.4).
    fn drawn(&mut self, n: usize) -> Result<Option<DrawnEntity>, RunError> {
        let model = float_to_int(self.extra(n, "modelindex"));
        let Some(file) = self.model_file(model)? else {
            return Ok(None);
        };
        let render_flags = float_to_int(self.extra(n, "renderflags"));
        let mut drawn_as = self.ways_drawn(n, render_flags);

        let mut origin = self.vector(n, "origin");
        let enemy = self.edict_of(self.extra_raw(n, "enemy"));
        let mut old_origin = self.extra_vector(n, "oldorigin");
        if enemy != 0 {
            old_origin -= self.extra_vector(enemy, "oldorigin");
        }
        let mut angles = self.vector(n, "angles").get();
        let (mut axes, scale) = if render_flags & USES_DIRECTIONS != 0 {
            let [forward, right, up] = self.directions();
            angles = Vec3::ZERO.get();
            ([forward, -right, up], 1.0)
        } else {
            if matches!(&file, ModelFile::Animated(model, _) if matches!(**model, AnimatedModel::Alias(_)))
            {
                let [pitch, _, roll] = &mut angles;
                *pitch *= self.setting_named("r_meshpitch", -1.0);
                *roll *= self.setting_named("r_meshroll", 1.0);
            }
            let (forward, right, up) = angle_vectors(angles);
            let scale = self.extra(n, "scale");
            let scale = if scale == 0.0 { 1.0 } else { scale };
            ([forward, -right, up], scale)
        };
        let holder = self.extra_raw(n, "tag_entity");
        match self.side().flavour {
            Flavour::DarkPlaces if holder != 0 => {
                let tag = float_to_int(self.extra(n, "tag_index"));
                let place = BoneMatrix::from_columns(axes, origin);
                let (place, last) = self.place_at_tag(place, (holder, tag))?;
                (axes, origin) = (place.columns(), place.place());
                let (weapons, hand) = weapon_flag();
                if float_to_int(self.extra(last, "renderflags")) & weapons != 0 {
                    drawn_as = drawn_as.with(hand);
                }
            }
            Flavour::DarkPlaces | Flavour::Fte => {}
        }

        let (player, shirt, trousers) = self.clothes_of(n);
        let tint = self.extra_vector(n, "colormod");
        let glow = self.extra_vector(n, "glowmod");
        let alpha = self.extra(n, "alpha");
        let shader = usize::try_from(float_to_int(self.extra(n, "forceshader")));
        let key = self.key_of(n);
        let side = self.side();
        let shader = shader
            .ok()
            .and_then(|number| side.shaders.get(number.checked_sub(1)?).map(Rc::clone));
        let custom_skin = side.skins.of(EdictNumber::new(n));
        Ok(Some(DrawnEntity {
            key,
            model,
            model_name: self.model_name(model).unwrap_or_default(),
            origin,
            old_origin,
            angles,
            axes,
            scale,
            drawn_as,
            shown: self.frame_state(n),
            player,
            shirt,
            trousers,
            tint: (!tint.is_zero()).then_some(tint),
            alpha: if alpha == 0.0 { 1.0 } else { alpha },
            glow: if glow.is_zero() {
                Vec3::splat(1.0)
            } else {
                glow
            },
            draw_flags: float_to_int(self.extra(n, "drawflags")),
            own_light: float_to_int(self.extra(n, "abslight")),
            skin: float_to_int(self.extra(n, "skin")),
            fatness: self.extra(n, "fatness"),
            shader,
            custom_skin,
            lighting: None,
        }))
    }

    /// The flags of `renderflags` and `effects` (CSM-18.2).
    fn ways_drawn(&self, n: usize, render_flags: i32) -> DrawnAs {
        let effects = float_to_int(self.extra(n, "effects"));
        let of_render = RENDER_FLAGS
            .into_iter()
            .filter(|(bit, _)| render_flags & bit != 0);
        let of_effects = EFFECTS.into_iter().filter(|(bit, _)| effects & bit != 0);
        let ways = of_render
            .chain(of_effects)
            .fold(DrawnAs::default(), |ways, (_, way)| ways.with(way));
        if effects & STEADY_WEAPON != 0 && ways.has(DrawnAs::WEAPON) {
            ways.with(DrawnAs::STEADY)
        } else {
            ways
        }
    }

    /// Whose skin an entity has, and the colours of its clothes (CSM-18.3).
    pub(super) fn clothes_of(&mut self, n: usize) -> (Option<usize>, ClothesColor, ClothesColor) {
        const MOST_PLAYERS: i32 = 255;
        const ROW: i32 = 0xf;
        const SHIRT_SHIFT: u32 = 4;
        let map = float_to_int(self.extra(n, "colormap"));
        if map == 0 {
            return (None, ClothesColor::SHIRT, ClothesColor::TROUSERS);
        }
        if (1..=MOST_PLAYERS).contains(&map) {
            let player = usize::try_from(map.saturating_sub(1)).unwrap_or(0);
            let known = self.side().frame.players.get(player);
            let colors = known.map(|player| (player.shirt, player.trousers));
            let (shirt, trousers) = colors.unwrap_or_default();
            return (Some(player), shirt, trousers);
        }
        let row = |bits: i32| ClothesColor::Row(u8::try_from(bits & ROW).unwrap_or(0));
        (None, row(map >> SHIRT_SHIFT), row(map))
    }
}

/// `CSQCRF_VIEWMODEL`, and what it does.
const fn weapon_flag() -> (i32, DrawnAs) {
    let [weapon, ..] = RENDER_FLAGS;
    weapon
}
