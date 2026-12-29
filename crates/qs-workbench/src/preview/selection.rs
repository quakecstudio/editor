// SPDX-License-Identifier: GPL-3.0-or-later

//! The edict selected in the running game: picked, read and its fields set.

use qs_commands::{Command, Outcome, Precondition};
use qs_engine::{Applied, InspectWhat};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::entities::Entities;
use super::error::PreviewError;
use super::{HasPreview, PlayState, Preview, entities};
use crate::ids::Edict;

impl Preview {
    /// The value typed for field `field` of edict `edict` while paused, which the game takes on
    /// resume.
    #[must_use]
    pub fn pending(&self, edict: Edict, field: &str) -> Option<&str> {
        self.pending
            .iter()
            .rev()
            .find(|(e, f, _)| *e == edict.get() && f == field)
            .map(|(_, _, value)| value.as_str())
    }

    /// The game's edicts and the selected one.
    #[must_use]
    pub const fn entities(&self) -> &Entities {
        &self.entities
    }

    /// Reads the game's edicts again (`inspect entities`).
    ///
    /// # Errors
    ///
    /// [`PreviewError::NotRunning`] with no host, or the bridge's error.
    pub fn refresh(&mut self) -> Result<(), PreviewError> {
        let answer = self.live_client()?.inspect(InspectWhat::Entities)?;
        self.entities.replace(&answer);
        Ok(())
    }

    /// Selects edict `edict`, reading its fields (`inspect edict`).
    ///
    /// # Errors
    ///
    /// [`PreviewError::NotRunning`] with no host, or the bridge's error.
    pub fn select(&mut self, edict: Edict) -> Result<(), PreviewError> {
        let answer = self
            .live_client()?
            .inspect(InspectWhat::Edict(edict.into()))?;
        self.entities.select(&answer);
        Ok(())
    }

    /// Selects the edict under the point `x`, `y` of the game's window, fractions from its top
    /// left (`pick`); the edict, or `None` when the pick hit none.
    ///
    /// # Errors
    ///
    /// [`PreviewError::NotRunning`] with no host, or the bridge's error.
    pub fn pick(&mut self, x: f64, y: f64) -> Result<Option<u32>, PreviewError> {
        let answer = self.live_client()?.pick(x, y)?;
        let Some(edict) = answer
            .get("edict")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .filter(|&n| n != 0)
        else {
            return Ok(None);
        };
        self.select(Edict::new(edict))?;
        Ok(Some(edict))
    }

    /// Sets field `field` of the selected edict to the value `text` names, read as the
    /// field's type, while the game is paused (`field/set`), and when the host applies it; an
    /// edit the host holds until the game resumes is listed in [`PreviewStatus`](super::PreviewStatus)'s `held`, and
    /// one it applied at once has the edict read again.
    ///
    /// # Errors
    ///
    /// [`PreviewError::NotPaused`] while the game runs, [`PreviewError::NoField`] for a field
    /// the selected edict lacks, [`PreviewError::BadValue`] for text that is not of its type,
    /// or the bridge's error.
    pub fn set_field(&mut self, field: &str, text: &str) -> Result<Applied, PreviewError> {
        if self.state != PlayState::Paused {
            return Err(PreviewError::NotPaused);
        }
        let selected = self
            .entities
            .selected()
            .ok_or_else(|| PreviewError::NoField(field.to_owned()))?;
        let edict = selected.edict;
        let kind = selected
            .fields
            .iter()
            .find(|f| f.name == field)
            .map(|f| f.kind().to_owned())
            .ok_or_else(|| PreviewError::NoField(field.to_owned()))?;
        let value = entities::parse_value(&kind, text).ok_or_else(|| PreviewError::BadValue {
            field: field.to_owned(),
            kind,
        })?;
        let applied = self.live_client()?.set_field(edict.into(), field, &value)?;
        match applied {
            // BRIDGE-4.4: while paused the host holds the edit until it resumes.
            Applied::OnResume => {
                self.pending
                    .push((edict.get(), field.to_owned(), text.trim().to_owned()))
            }
            Applied::Now => self.select(edict)?,
        }
        Ok(applied)
    }
}

/// The id of the command that selects an edict.
pub const SELECT: &str = "preview.select";

/// The id of the command that selects the edict under a point of the game's window.
pub(crate) const PICK: &str = "preview.pick";

/// The id of the command that sets a field of the selected edict.
pub const SET_FIELD: &str = "preview.set_field";

/// The parameters of `preview.select`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SelectParams {
    /// The edict's number.
    pub edict: Edict,
}

/// The parameters of `preview.pick`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PickParams {
    /// The point across the game's window, from 0 at its left to 1 at its right.
    pub x: f64,
    /// The point down the game's window, from 0 at its top to 1 at its bottom.
    pub y: f64,
}

/// The parameters of `preview.set_field`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetFieldParams {
    /// The selected edict's field.
    pub field: String,
    /// The value as the Properties panel writes it: `3`, `'1 2 3'`, `"text"`, `player #1`.
    pub value: String,
}

/// The selected edict, as `preview.select`, `preview.pick` and `preview.set_field` leave it.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct SelectedEntity {
    /// The edict's number, or none when nothing is selected.
    pub edict: Option<Edict>,
    /// Its classname.
    pub classname: Option<String>,
}

impl SelectedEntity {
    /// What a pick answers: the edict its ray `hit`, now selected, or no edict when it hit
    /// none, whatever was selected before.
    pub(super) fn picked(preview: &Preview, hit: Option<u32>) -> Self {
        match hit {
            Some(_) => Self::of(preview),
            None => Self {
                edict: None,
                classname: None,
            },
        }
    }

    pub(super) fn of(preview: &Preview) -> Self {
        let selected = preview.entities().selected();
        Self {
            edict: selected.map(|s| s.edict),
            classname: selected.map(|s| s.classname.clone()),
        }
    }
}

/// `preview.select`: selects an edict and reads its fields.
pub(super) struct SelectCommand;

impl<C: HasPreview + 'static> Command<C> for SelectCommand {
    const ID: &'static str = SELECT;
    const SUMMARY: &'static str = "Selects an edict of the running game and reads its fields \
        for the Properties panel.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Game];
    type Params = SelectParams;
    type Output = SelectedEntity;
    type Error = PreviewError;

    fn run(
        &self,
        context: &mut C,
        SelectParams { edict }: SelectParams,
    ) -> Result<Outcome<SelectedEntity, C>, PreviewError> {
        let (_, preview) = context.workbench_and_preview();
        preview.select(edict)?;
        Ok(Outcome::outside_history(SelectedEntity::of(preview)))
    }
}

/// `preview.pick`: selects the edict under a point of the game's window.
pub(super) struct PickCommand;

impl<C: HasPreview + 'static> Command<C> for PickCommand {
    const ID: &'static str = PICK;
    const SUMMARY: &'static str = "Selects the edict under a point of the game's window. A \
        point with no edict under it answers none and leaves the selection as it was.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Game];
    type Params = PickParams;
    type Output = SelectedEntity;
    type Error = PreviewError;

    fn run(
        &self,
        context: &mut C,
        PickParams { x, y }: PickParams,
    ) -> Result<Outcome<SelectedEntity, C>, PreviewError> {
        let (_, preview) = context.workbench_and_preview();
        let hit = preview.pick(x, y)?;
        Ok(Outcome::outside_history(SelectedEntity::picked(
            preview, hit,
        )))
    }
}

/// What `preview.set_field` answers: the selected edict, and when the value takes effect.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct FieldSet {
    /// The selected edict.
    #[serde(flatten)]
    pub entity: SelectedEntity,
    /// When the value takes effect.
    pub applied: Applied,
}

/// `preview.set_field`: sets a field of the selected edict while the game is paused.
pub(super) struct SetFieldCommand;

impl<C: HasPreview + 'static> Command<C> for SetFieldCommand {
    const ID: &'static str = SET_FIELD;
    const SUMMARY: &'static str = "Sets a field of the selected edict while the game is \
        paused, the value read as the field's type. The game is given the value when it \
        resumes, and reads the old one until then (`applied`: `on_resume`); each poll lists the \
        fields waiting (`held`).";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::PausedGame];
    type Params = SetFieldParams;
    type Output = FieldSet;
    type Error = PreviewError;

    fn run(
        &self,
        context: &mut C,
        SetFieldParams { field, value }: SetFieldParams,
    ) -> Result<Outcome<FieldSet, C>, PreviewError> {
        let (_, preview) = context.workbench_and_preview();
        let applied = preview.set_field(&field, &value)?;
        Ok(Outcome::outside_history(FieldSet {
            entity: SelectedEntity::of(preview),
            applied,
        }))
    }
}
