//! The definitions: types, fields, options, relations. The same format for the three levels
//! and for the files on disk (see `docs/schema.md`, "Formato delle definizioni").

use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

/// Version of the schema file format (distinct from that of the objects).
pub const SCHEMA_FORMAT: u32 = 1;

/// The level a definition comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// In the program.
    #[default]
    Core,
    /// Admin package.
    Standard,
    /// User's schema.
    User,
}

/// An option of a `select` or `multi_select` field.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OptionDef {
    /// The option's stable id.
    pub id: Uuid,
    /// The key used in the object files.
    pub key: String,
    /// The label shown.
    pub label: String,
    /// An optional color hint for the UI.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Whether the option is no longer offered for new values.
    #[serde(default, skip_serializing_if = "is_false")]
    pub deprecated: bool,
}

/// The kind of a field, with its options.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FieldKind {
    /// A single short line of text.
    Text,
    /// A longer multiline text.
    LongText,
    /// A number, with optional decimals, unit and range bounds.
    Number {
        /// Decimal places to show.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        decimals: Option<u8>,
        /// The unit label, if any.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unit: Option<String>,
        /// The minimum allowed value.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min: Option<f64>,
        /// The maximum allowed value.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max: Option<f64>,
    },
    /// A yes/no flag.
    Boolean,
    /// A calendar date.
    Date,
    /// A single choice among the options.
    Select {
        /// The choices.
        #[serde(default)]
        options: Vec<OptionDef>,
    },
    /// Several choices among the options.
    MultiSelect {
        /// The choices.
        #[serde(default)]
        options: Vec<OptionDef>,
    },
    /// Free-form tags.
    Tags,
    /// A web address.
    Url,
    /// Alternative names of the object.
    Aliases,
    /// A picture.
    Image,
    /// A date in a story's invented calendar: `{"calendario", "anno", "mese",
    /// "giorno", "ora"}` (see `docs/calendari.md`).
    StoryDate,
}

impl FieldKind {
    /// The kind name as used in the files (`text`, `long_text`, …).
    pub fn name(&self) -> &'static str {
        match self {
            FieldKind::Text => "text",
            FieldKind::LongText => "long_text",
            FieldKind::Number { .. } => "number",
            FieldKind::Boolean => "boolean",
            FieldKind::Date => "date",
            FieldKind::Select { .. } => "select",
            FieldKind::MultiSelect { .. } => "multi_select",
            FieldKind::Tags => "tags",
            FieldKind::Url => "url",
            FieldKind::Aliases => "aliases",
            FieldKind::Image => "image",
            FieldKind::StoryDate => "story_date",
        }
    }

    /// The options, for `select` and `multi_select`.
    ///
    /// An empty slice for every other kind.
    pub fn options(&self) -> &[OptionDef] {
        match self {
            FieldKind::Select { options } | FieldKind::MultiSelect { options } => options,
            _ => &[],
        }
    }
}

/// A field of a type (or an attribute of a relation).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FieldDef {
    /// The field's stable id.
    pub id: Uuid,
    /// Key in the object files. In the standard package it may be missing: the `id` stands.
    #[serde(default)]
    pub key: String,
    /// The label shown.
    pub label: String,
    /// The field's kind (text, number, …) with its options.
    #[serde(flatten)]
    pub kind: FieldKind,
    /// An optional help text for the UI.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub help: Option<String>,
    /// The default value for new objects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
    /// Whether the field is no longer offered.
    #[serde(default, skip_serializing_if = "is_false")]
    pub deprecated: bool,
    /// Level it comes from (computed on load; it is not in the files).
    #[serde(default, skip_deserializing)]
    pub level: Level,
}

/// The file of a type: a new type (`key`) or the extension of a lower level's type
/// (`extends`), which adds fields.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TypeFile {
    /// The schema format version ([`SCHEMA_FORMAT`]).
    pub format: u32,
    /// The type's stable id.
    pub id: Uuid,
    /// The type key; missing or empty for extensions.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub key: String,
    /// The key of the lower-level type this one extends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extends: Option<String>,
    /// The label, when defining or overriding it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// The plural form of the label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plural: Option<String>,
    /// Whether objects of this type have a body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<bool>,
    /// The field whose value titles the object.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_field: Option<String>,
    /// The proposed child types.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<String>,
    /// The declared fields.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<FieldDef>,
    /// Only for standard-level extensions: new labels for existing fields.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub field_labels: std::collections::BTreeMap<String, String>,
    /// Whether the type is no longer offered.
    #[serde(default, skip_serializing_if = "is_false")]
    pub deprecated: bool,
    /// Whether the type is hidden from the new-object menu.
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
}

/// How many links one side of a relation admits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Cardinality {
    /// At most one object.
    One,
    /// Any number of objects.
    #[default]
    Many,
}

/// A relation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RelationDef {
    /// The schema format version ([`SCHEMA_FORMAT`]).
    pub format: u32,
    /// The relation's stable id.
    pub id: Uuid,
    /// The relation key.
    #[serde(default)]
    pub key: String,
    /// The label on the from side.
    pub label: String,
    /// The label on the to (inverse) side.
    pub inverse_label: String,
    /// Types allowed as owners; empty means any.
    #[serde(default)]
    pub from: Vec<String>,
    /// Types allowed as targets; empty means any.
    #[serde(default)]
    pub to: Vec<String>,
    /// How many targets an owner may have.
    #[serde(default)]
    pub cardinality: Cardinality,
    /// How many owners a target may have.
    #[serde(default)]
    pub inverse_cardinality: Cardinality,
    /// Whether the targets keep an order.
    #[serde(default, skip_serializing_if = "is_false")]
    pub ordered: bool,
    /// Whether the relation goes both ways (same type on both sides).
    #[serde(default, skip_serializing_if = "is_false")]
    pub symmetric: bool,
    /// Tree relation: the links are the parent's `figli`, they do not live in `rel`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub structural: bool,
    /// Attributes attached to each link.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attributes: Vec<FieldDef>,
    /// Whether the relation is no longer offered.
    #[serde(default, skip_serializing_if = "is_false")]
    pub deprecated: bool,
    /// Level it comes from (computed on load; it is not in the files).
    #[serde(default, skip_deserializing)]
    pub level: Level,
}

impl RelationDef {
    /// `true` if an object of the given type can be the owner (the `from` side).
    pub fn allows_from(&self, type_key: &str) -> bool {
        self.from.is_empty() || self.from.iter().any(|t| t == type_key)
    }

    /// `true` if an object of the given type can be the target (the `to` side).
    pub fn allows_to(&self, type_key: &str) -> bool {
        self.to.is_empty() || self.to.iter().any(|t| t == type_key)
    }
}

/// A type of the effective schema, with the fields of all levels.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TypeDef {
    /// The type's stable id.
    pub id: Uuid,
    /// The type key.
    pub key: String,
    /// The label shown.
    pub label: String,
    /// The plural of the label.
    pub plural: String,
    /// The level the definition comes from.
    pub level: Level,
    /// Whether objects have a body.
    pub body: bool,
    /// The field whose value titles the object.
    pub title_field: String,
    /// Proposed children (without structural-relation types: see `Schema::children_of`).
    pub children: Vec<String>,
    /// The fields, merged across levels.
    pub fields: Vec<FieldDef>,
    /// Whether the type is no longer offered.
    pub deprecated: bool,
    /// Whether the type is hidden from the new-object menu.
    pub hidden: bool,
}

impl TypeDef {
    /// The field with the given key, if declared.
    pub fn field(&self, key: &str) -> Option<&FieldDef> {
        self.fields.iter().find(|f| f.key == key)
    }
}

/// The standard package, and the core, which has the same shape plus the reserved keys.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Package {
    /// The schema format version ([`SCHEMA_FORMAT`]).
    pub format: u32,
    /// The package version.
    pub version: u64,
    /// Keys reserved for the core.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reserved: Vec<String>,
    /// The declared types.
    #[serde(default)]
    pub types: Vec<TypeFile>,
    /// The declared relations.
    #[serde(default)]
    pub relations: Vec<RelationDef>,
}

/// Returns `true` when the bool is `false` (for serde `skip_serializing_if`).
fn is_false(b: &bool) -> bool {
    !*b
}
