// SPDX-License-Identifier: GPL-3.0-or-later

//! A command's parameters as a form (UI-10): the fields its JSON Schema describes, and the
//! parameter object made from what was entered in them, for the palette's parameter prompt and
//! the command line. Each field says what it is, what kind of value it takes, what leaving it
//! empty does, and where its values come from (UI-24, L-119).

use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The schema keyword a parameter's [`ValueSource`] is written under, which the registry adds
/// from [`crate::Command::SOURCES`].
pub const SOURCE_KEY: &str = "x-source";

/// The schema keyword the registry writes on a path parameter the command only reads, from
/// [`crate::Command::READS`]; its value is [`READ_PATH`].
pub const PATH_USE_KEY: &str = "x-path-use";

/// The value of [`PATH_USE_KEY`]: the command only reads the path.
pub const READ_PATH: &str = "read";

/// The names of the parameters `schema` marks as paths the command only reads, at any depth.
#[must_use]
pub fn read_parameters(schema: &Value) -> Vec<String> {
    let mut names = Vec::new();
    let mut stack = vec![schema];
    while let Some(value) = stack.pop() {
        match value {
            Value::Object(object) => {
                if let Some(Value::Object(properties)) = object.get("properties") {
                    for (name, property) in properties {
                        let read = property.get(PATH_USE_KEY).and_then(Value::as_str);
                        if read == Some(READ_PATH) && !names.contains(name) {
                            names.push(name.clone());
                        }
                    }
                }
                stack.extend(object.values());
            }
            Value::Array(items) => stack.extend(items),
            _ => {}
        }
    }
    names
}

/// The words in a parameter's description that say what leaving it empty does, when its schema
/// gives no default value: "the start of the file when absent", "16 when not given", "100
/// without it", "every entity with none". They are found in any case, across a line break,
/// at the end of a clause.
const EMPTY_SAYS: [&str; 5] = [
    "when absent",
    "when not given",
    "when none is given",
    "without it",
    "with none",
];

/// What may follow [`EMPTY_SAYS`]' words: the end of a clause, so "with none." says what an
/// empty value does and "with none of their faces" does not.
const CLAUSE_ENDS: [char; 3] = ['.', ',', ';'];

/// Whether `says` is in `words` at the end of a clause: before `.`, `,`, `;` or the end.
fn ends_a_clause(words: &str, says: &str) -> bool {
    words.match_indices(says).any(|(at, _)| {
        words
            .get(at.saturating_add(says.len())..)
            .and_then(|rest| rest.chars().next())
            .is_none_or(|next| CLAUSE_ENDS.contains(&next))
    })
}

/// Where the values of a parameter that takes a name of something in the workspace come from,
/// which the workspace answers ([`SourceValues`]). None is a closed set: a value not offered,
/// such as a new file's path, may still be given.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum ValueSource {
    /// The source files the open project compiles, shown by path from its root. A file it
    /// does not compile, such as a new one, is typed.
    ProjectFiles,
    /// The `.map` files under the project's root, shown by path from it; folders whose name
    /// starts with `.` are passed over, and links are not followed.
    Maps,
    /// The open map's entities, by number.
    Entities,
    /// The classnames the project's QuakeC defines.
    Classnames,
    /// The project's QuakeC symbols.
    Symbols,
    /// The textures the open map can use.
    Textures,
}

impl ValueSource {
    /// Every source, in the order the reference lists them.
    pub const ALL: [Self; 6] = [
        Self::ProjectFiles,
        Self::Maps,
        Self::Entities,
        Self::Classnames,
        Self::Symbols,
        Self::Textures,
    ];

    /// The keyword it is written as in a schema.
    #[must_use]
    pub const fn keyword(self) -> &'static str {
        match self {
            Self::ProjectFiles => "project_files",
            Self::Maps => "maps",
            Self::Entities => "entities",
            Self::Classnames => "classnames",
            Self::Symbols => "symbols",
            Self::Textures => "textures",
        }
    }

    /// The source written as `keyword`.
    #[must_use]
    pub fn of_keyword(keyword: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|source| source.keyword() == keyword)
    }
}

/// One value offered for a parameter, as the command is given it, with what it names when
/// that is not the value itself: an entity's classname beside its number, a choice's meaning
/// (UI-24).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    /// The value, as the command is given it.
    pub value: String,
    /// What it is shown as, when that is shorter than the value: a project's file by its path
    /// from the project's root, where the command takes the whole path.
    pub shown: Option<String>,
    /// What it names or means, when there is more to say.
    pub note: Option<String>,
}

impl Offer {
    /// `value`, with nothing more to say.
    #[must_use]
    pub fn plain(value: impl Into<String>) -> Self {
        Self::noted(value, None)
    }

    /// `value`, with `note` saying what it names.
    #[must_use]
    pub fn noted(value: impl Into<String>, note: Option<String>) -> Self {
        Self {
            value: value.into(),
            shown: None,
            note,
        }
    }

    /// `value`, shown as `shown`.
    #[must_use]
    pub fn shown_as(value: impl Into<String>, shown: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            shown: Some(shown.into()),
            note: None,
        }
    }

    /// What it is shown as: [`Self::shown`], else the value.
    #[must_use]
    pub fn label(&self) -> &str {
        self.shown.as_deref().unwrap_or(&self.value)
    }

    /// How well it matches `typed`, already lowercased: its label or value starting with it,
    /// holding it, or only its note holding it; `None` when nothing of it holds it.
    fn rank(&self, typed: &str) -> Option<Match> {
        let label = self.label().to_lowercase();
        let value = self.value.to_lowercase();
        if label.starts_with(typed) || value.starts_with(typed) {
            Some(Match::Starts)
        } else if label.contains(typed) || value.contains(typed) {
            Some(Match::Holds)
        } else {
            self.note
                .as_ref()
                .filter(|note| note.to_lowercase().contains(typed))
                .map(|_| Match::Note)
        }
    }
}

/// How an offer matches what is typed, best first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Match {
    /// Its label or value starts with it.
    Starts,
    /// Its label or value holds it.
    Holds,
    /// Only its note holds it: an entity found by its classname.
    Note,
}

/// The values offered for one parameter, in the order to offer them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Offers(pub Vec<Offer>);

impl Offers {
    /// Those that hold `typed`, ignoring case: those whose label or value starts with it
    /// first, then those whose label or value holds it, each in their order. When none
    /// does, those whose note holds it, as an entity typed by its classname. Nothing typed
    /// keeps them all.
    #[must_use]
    pub fn narrowed(&self, typed: &str) -> Vec<&Offer> {
        let typed = typed.trim().to_lowercase();
        let mut ranked: Vec<(Match, &Offer)> = self
            .0
            .iter()
            .filter_map(|offer| offer.rank(&typed).map(|rank| (rank, offer)))
            .collect();
        ranked.sort_by_key(|&(rank, _)| rank);
        if ranked.iter().any(|&(rank, _)| rank != Match::Note) {
            ranked.retain(|&(rank, _)| rank != Match::Note);
        }
        ranked.into_iter().map(|(_, offer)| offer).collect()
    }

    /// What the command is given for `typed`: the value of the offer shown as `typed`, as a
    /// project's file typed by the path the list shows; else `typed` itself.
    #[must_use]
    pub fn resolved<'a>(&'a self, typed: &'a str) -> &'a str {
        self.0
            .iter()
            .find(|offer| offer.label() == typed.trim())
            .map_or(typed, |offer| offer.value.as_str())
    }
}

/// What answers a [`ValueSource`]: the workspace, for the values it holds now.
pub trait SourceValues {
    /// The values of `source` now, in the order to offer them; none when there is nothing to
    /// draw them from, such as entities with no map open.
    fn values(&mut self, source: ValueSource) -> Vec<Offer>;
}

/// A context with no workspace answers nothing.
impl SourceValues for () {
    fn values(&mut self, _: ValueSource) -> Vec<Offer> {
        Vec::new()
    }
}

/// One choice of a field that takes one of a fixed set of values.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    /// The value it stands for.
    pub value: Value,
    /// What it means, if the schema says.
    pub description: Option<String>,
}

/// What a field takes.
#[derive(Clone, Debug, PartialEq)]
pub enum FieldKind {
    /// One of these values: an `enum`, or a `oneOf` of `const`s.
    Choice(Vec<Choice>),
    /// A string.
    Text,
    /// A number.
    Number,
    /// A whole number.
    Integer,
    /// True or false.
    Boolean,
    /// Any other value, entered as JSON.
    Json,
}

/// One parameter of a command, as its schema describes it.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    /// The parameter's name.
    pub name: String,
    /// What it is, if the schema says.
    pub description: Option<String>,
    /// What it takes.
    pub kind: FieldKind,
    /// Whether the command needs it.
    pub required: bool,
    /// The value it takes when left empty, when the schema gives one other than `null`.
    pub default: Option<Value>,
    /// Where its values come from, when the workspace holds them.
    pub source: Option<ValueSource>,
}

impl FieldKind {
    /// The values it is one of, as they are typed, each with its meaning; none for a kind that
    /// is no fixed set.
    #[must_use]
    pub fn choices(&self) -> Vec<Offer> {
        match self {
            Self::Choice(choices) => choices
                .iter()
                .map(|choice| Offer::noted(plain(&choice.value), choice.description.clone()))
                .collect(),
            Self::Text | Self::Number | Self::Integer | Self::Boolean | Self::Json => Vec::new(),
        }
    }
}

impl Field {
    /// Whether it says what leaving it empty does: a required one need not, an optional one by
    /// a default value in its schema or its description's "when absent" or "when not given".
    #[must_use]
    pub fn states_default(&self) -> bool {
        self.required
            || self.default.is_some()
            || self.description.as_deref().is_some_and(|description| {
                let words = description
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .to_lowercase();
                EMPTY_SAYS.iter().any(|says| ends_a_clause(&words, says))
            })
    }

    /// The values to offer for it: its choices, or what `answers` holds of its source.
    #[must_use]
    pub fn offers(&self, answers: &mut dyn SourceValues) -> Offers {
        Offers(match self.source {
            Some(source) => answers.values(source),
            None => self.kind.choices(),
        })
    }
}

/// A value as it is typed: a string's text, any other value as JSON.
#[must_use]
pub fn plain(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// What was entered in one field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    /// The text typed: a [`FieldKind::Text`], number or JSON value; empty for none.
    Text(String),
    /// The index of the choice picked, or `None`.
    Choice(Option<usize>),
    /// A [`FieldKind::Boolean`]'s value.
    Bool(bool),
}

impl Input {
    /// What a field of `kind` starts with: empty, nothing picked, or false.
    #[must_use]
    pub fn empty(kind: &FieldKind) -> Self {
        match kind {
            FieldKind::Choice(_) => Self::Choice(None),
            FieldKind::Boolean => Self::Bool(false),
            FieldKind::Text | FieldKind::Number | FieldKind::Integer | FieldKind::Json => {
                Self::Text(String::new())
            }
        }
    }
}

/// Why the entered values are not a parameter object.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParamError {
    /// A required field has nothing in it.
    Missing(String),
    /// A number field holds something else.
    NotNumber(String),
    /// A whole-number field holds something else.
    NotInteger(String),
    /// A JSON field holds something that is not JSON.
    NotJson(String),
    /// The inputs do not match the fields.
    Mismatch(String),
    /// A field of a fixed set holds something that is none of its values, which it lists.
    NotOneOf {
        /// The field's name.
        name: String,
        /// The values it may take, as they are typed.
        values: Vec<String>,
    },
}

impl fmt::Display for ParamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(name) => write!(f, "`{name}` is required"),
            Self::NotNumber(name) => write!(f, "`{name}` takes a number"),
            Self::NotInteger(name) => write!(f, "`{name}` takes a whole number"),
            Self::NotJson(name) => write!(f, "`{name}` takes a JSON value"),
            Self::Mismatch(name) => write!(f, "`{name}` was entered as the wrong kind"),
            Self::NotOneOf { name, values } => {
                write!(f, "`{name}` takes one of: {}", values.join(", "))
            }
        }
    }
}

impl std::error::Error for ParamError {}

/// The fields of the parameter object `schema` describes, in the order of its `properties`:
/// required ones first, then the rest, each in name order. A `$ref` to the schema's `$defs`
/// is followed.
#[must_use]
pub fn fields(schema: &Value) -> Vec<Field> {
    let required: Vec<&str> = schema
        .get("required")
        .and_then(Value::as_array)
        .map_or_default(|names| names.iter().filter_map(Value::as_str).collect());
    let Some(properties) = schema.get("properties").and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut fields: Vec<Field> = properties
        .iter()
        .map(|(name, property)| {
            let target = resolve(schema, property);
            let description = property
                .get("description")
                .or_else(|| target.get("description"))
                .and_then(Value::as_str)
                .map(str::to_owned);
            let default = property
                .get("default")
                .or_else(|| target.get("default"))
                .filter(|value| !value.is_null())
                .cloned();
            let source = property
                .get(SOURCE_KEY)
                .and_then(Value::as_str)
                .and_then(ValueSource::of_keyword);
            Field {
                name: name.clone(),
                description,
                kind: kind(schema, target),
                required: required.contains(&name.as_str()),
                default,
                source,
            }
        })
        .collect();
    fields.sort_by(|a, b| {
        b.required
            .cmp(&a.required)
            .then_with(|| a.name.cmp(&b.name))
    });
    fields
}

/// `property`, or the definition its `$ref` names in `schema`'s `$defs`.
fn resolve<'a>(schema: &'a Value, property: &'a Value) -> &'a Value {
    property
        .get("$ref")
        .and_then(Value::as_str)
        .and_then(|reference| reference.strip_prefix("#/$defs/"))
        .and_then(|name| schema.get("$defs").and_then(|defs| defs.get(name)))
        .unwrap_or(property)
}

/// What a property's schema takes, `schema` holding its `$defs`. An optional value's `null`,
/// `"type": ["string", "null"]` or `"anyOf": [{...}, {"type": "null"}]`, is no kind of its own:
/// the field takes the other, and leaving it empty is its `null`.
fn kind(root: &Value, schema: &Value) -> FieldKind {
    let is_null = |option: &Value| option.get("type").and_then(Value::as_str) == Some("null");
    if let Some([first, second]) = schema
        .get("anyOf")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
    {
        match (is_null(first), is_null(second)) {
            (false, true) => return kind(root, resolve(root, first)),
            (true, false) => return kind(root, resolve(root, second)),
            (true, true) | (false, false) => {}
        }
    }
    if let Some(values) = schema.get("enum").and_then(Value::as_array) {
        let choices = values
            .iter()
            .filter(|value| !value.is_null())
            .map(|value| Choice {
                value: value.clone(),
                description: None,
            })
            .collect();
        return FieldKind::Choice(choices);
    }
    if let Some(options) = schema.get("oneOf").and_then(Value::as_array) {
        let choices: Option<Vec<Choice>> = options
            .iter()
            .map(|option| {
                option.get("const").map(|value| Choice {
                    value: value.clone(),
                    description: option
                        .get("description")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                })
            })
            .collect();
        if let Some(choices) = choices {
            return FieldKind::Choice(choices);
        }
    }
    let named = match schema.get("type") {
        Some(Value::Array(types)) => match types.as_slice() {
            [Value::String(one), Value::String(null)]
            | [Value::String(null), Value::String(one)]
                if null == "null" && one != "null" =>
            {
                Some(one.as_str())
            }
            _ => None,
        },
        other => other.and_then(Value::as_str),
    };
    match named {
        Some("string") => FieldKind::Text,
        Some("number") => FieldKind::Number,
        Some("integer") => FieldKind::Integer,
        Some("boolean") => FieldKind::Boolean,
        Some(_) | None => FieldKind::Json,
    }
}

/// The parameter object `inputs` make for `fields`, one input per field in order. A field left
/// empty is left out, which is an error for a required one.
///
/// # Errors
///
/// [`ParamError`] for a required field left empty, a number, whole number or JSON field that
/// does not hold one, or an input of the wrong kind for its field.
pub fn object(fields: &[Field], inputs: &[Input]) -> Result<Value, ParamError> {
    let mut object = Map::new();
    for (field, input) in fields.iter().zip(inputs) {
        let name = || field.name.clone();
        let value = match (&field.kind, input) {
            (FieldKind::Choice(choices), Input::Choice(picked)) => {
                picked.and_then(|i| choices.get(i)).map(|c| c.value.clone())
            }
            (FieldKind::Boolean, Input::Bool(value)) => Some(Value::Bool(*value)),
            (_, Input::Text(text)) if text.trim().is_empty() => None,
            (FieldKind::Text, Input::Text(text)) => Some(Value::String(text.clone())),
            (FieldKind::Number, Input::Text(text)) => {
                let number: f64 = text
                    .trim()
                    .parse()
                    .map_err(|_| ParamError::NotNumber(name()))?;
                Some(
                    serde_json::Number::from_f64(number)
                        .map(Value::Number)
                        .ok_or_else(|| ParamError::NotNumber(name()))?,
                )
            }
            (FieldKind::Integer, Input::Text(text)) => {
                let number: i64 = text
                    .trim()
                    .parse()
                    .map_err(|_| ParamError::NotInteger(name()))?;
                Some(Value::from(number))
            }
            (FieldKind::Json, Input::Text(text)) => {
                Some(serde_json::from_str(text).map_err(|_| ParamError::NotJson(name()))?)
            }
            _ => return Err(ParamError::Mismatch(name())),
        };
        match value {
            Some(value) => {
                object.insert(field.name.clone(), value);
            }
            None if field.required => return Err(ParamError::Missing(name())),
            None => {}
        }
    }
    if inputs.len() != fields.len() {
        let name = fields
            .get(inputs.len())
            .map_or_else(String::new, |f| f.name.clone());
        return Err(ParamError::Mismatch(name));
    }
    Ok(Value::Object(object))
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        clippy::indexing_slicing,
        reason = "test code: a failed unwrap or index is a failed test"
    )]

    use serde_json::json;

    use super::{Choice, FieldKind, Input, ParamError, fields, object};

    fn toggle_panel() -> serde_json::Value {
        json!({
            "$defs": {"Panel": {"description": "A panel.", "oneOf": [
                {"const": "left", "description": "Project.", "type": "string"},
                {"const": "right", "description": "Properties.", "type": "string"}
            ]}},
            "properties": {"panel": {"$ref": "#/$defs/Panel", "description": "The panel."}},
            "required": ["panel"],
            "type": "object"
        })
    }

    fn every_kind() -> serde_json::Value {
        json!({
            "properties": {
                "size": {"type": "number", "format": "float"},
                "count": {"type": "integer"},
                "name": {"type": "string", "description": "A name."},
                "on": {"type": "boolean"},
                "theme": {"enum": ["dark", "light"]},
                "value": {}
            },
            "required": ["size", "name"],
            "type": "object"
        })
    }

    // UI-10: a field per property, required ones first, each kind read from its schema, a
    // `$ref` followed into `$defs`.
    #[test]
    fn a_schema_is_its_fields() {
        let found = fields(&toggle_panel());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "panel");
        assert!(found[0].required);
        assert_eq!(found[0].description.as_deref(), Some("The panel."));
        assert_eq!(
            found[0].kind,
            FieldKind::Choice(vec![
                Choice {
                    value: json!("left"),
                    description: Some("Project.".to_owned()),
                },
                Choice {
                    value: json!("right"),
                    description: Some("Properties.".to_owned()),
                },
            ])
        );
        let all = fields(&every_kind());
        let names: Vec<&str> = all.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["name", "size", "count", "on", "theme", "value"]);
        let kinds: Vec<&FieldKind> = all.iter().map(|f| &f.kind).collect();
        assert_eq!(kinds[0], &FieldKind::Text);
        assert_eq!(kinds[1], &FieldKind::Number);
        assert_eq!(kinds[2], &FieldKind::Integer);
        assert_eq!(kinds[3], &FieldKind::Boolean);
        assert!(matches!(kinds[4], FieldKind::Choice(c) if c.len() == 2));
        assert_eq!(kinds[5], &FieldKind::Json);
        assert_eq!(all[0].description.as_deref(), Some("A name."));
        assert!(
            fields(&json!({"type": "object"})).is_empty(),
            "no parameters"
        );
        let unresolved = json!({"properties": {"x": {"$ref": "#/$defs/Gone", "type": "string"}}});
        assert_eq!(fields(&unresolved)[0].kind, FieldKind::Text);
        let mixed = json!({"properties": {"x": {"oneOf": [{"const": 1}, {"type": "string"}]}}});
        assert_eq!(fields(&mixed)[0].kind, FieldKind::Json, "not all constants");
    }

    // UI-10: what was entered becomes the parameter object; an empty optional field is left
    // out.
    #[test]
    fn inputs_make_the_parameter_object() {
        let toggle = fields(&toggle_panel());
        assert_eq!(
            object(&toggle, &[Input::Choice(Some(1))]).unwrap(),
            json!({"panel": "right"})
        );
        let all = fields(&every_kind());
        let text = |s: &str| Input::Text(s.to_owned());
        let inputs = [
            text("x"),
            text(" 1.5 "),
            text("3"),
            Input::Bool(true),
            Input::Choice(Some(0)),
            text("[1, 2]"),
        ];
        assert_eq!(
            object(&all, &inputs).unwrap(),
            json!({"name": "x", "size": 1.5, "count": 3, "on": true, "theme": "dark", "value": [1, 2]})
        );
        let sparse = [
            text("x"),
            text("2"),
            text(""),
            Input::Bool(false),
            Input::Choice(None),
            text(" "),
        ];
        assert_eq!(
            object(&all, &sparse).unwrap(),
            json!({"name": "x", "size": 2.0, "on": false})
        );
        assert_eq!(object(&[], &[]).unwrap(), json!({}));
    }

    // UI-10: each way the entered values fail to make a parameter object.
    #[test]
    fn bad_inputs_are_refused() {
        let all = fields(&every_kind());
        let text = |s: &str| Input::Text(s.to_owned());
        let with = |i: usize, input: Input| {
            let mut inputs = vec![
                text("x"),
                text("1"),
                text(""),
                Input::Bool(false),
                Input::Choice(None),
                text(""),
            ];
            inputs[i] = input;
            object(&all, &inputs)
        };
        assert_eq!(
            with(0, text(" ")),
            Err(ParamError::Missing("name".to_owned()))
        );
        assert_eq!(
            with(1, text("big")),
            Err(ParamError::NotNumber("size".to_owned()))
        );
        assert_eq!(
            with(1, text("NaN")),
            Err(ParamError::NotNumber("size".to_owned()))
        );
        assert_eq!(
            with(2, text("1.5")),
            Err(ParamError::NotInteger("count".to_owned()))
        );
        assert_eq!(
            with(5, text("{")),
            Err(ParamError::NotJson("value".to_owned()))
        );
        assert_eq!(
            with(3, text("yes")),
            Err(ParamError::Mismatch("on".to_owned()))
        );
        assert_eq!(
            object(&all, &[text("x")]),
            Err(ParamError::Mismatch("size".to_owned())),
            "too few inputs"
        );
        let toggle = fields(&toggle_panel());
        assert_eq!(
            object(&toggle, &[Input::Choice(None)]),
            Err(ParamError::Missing("panel".to_owned()))
        );
        assert_eq!(
            object(&toggle, &[Input::Choice(Some(9))]),
            Err(ParamError::Missing("panel".to_owned())),
            "a choice past the end is no choice"
        );
        assert_eq!(
            ParamError::Missing("x".to_owned()).to_string(),
            "`x` is required"
        );
        assert_eq!(Input::empty(&FieldKind::Boolean), Input::Bool(false));
        assert_eq!(Input::empty(&FieldKind::Number), text(""));
        assert_eq!(
            Input::empty(&FieldKind::Choice(Vec::new())),
            Input::Choice(None)
        );
    }
}
