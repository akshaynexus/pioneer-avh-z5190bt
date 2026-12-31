//! One schema for build-time JSON input and read-only receiver data.
use serde::Deserialize;

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Category<Text, Sections> {
    pub id: Text,
    pub title: Text,
    pub icon: Text,
    pub summary: Text,
    pub sections: Sections,
}
#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Page<Text, Rows> {
    pub id: Text,
    pub title: Text,
    pub icon: Text,
    pub note: Text,
    pub rows: Rows,
}
#[derive(Copy, Clone, Eq, PartialEq, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Toggle,
    Choice,
    Range,
    Action,
    Read,
}
#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Row<Text, Options> {
    pub id: Text,
    pub label: Text,
    pub kind: Kind,
    #[serde(default)]
    pub unit: Text,
    #[serde(default)]
    pub caption: Text,
    #[serde(default)]
    pub options: Options,
    #[serde(default)]
    pub initial: i16,
    #[serde(default)]
    pub min: i16,
    #[serde(default)]
    pub max: i16,
    #[serde(default)]
    pub step: i16,
}
