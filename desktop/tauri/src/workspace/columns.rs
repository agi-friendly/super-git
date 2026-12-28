//! Private display preferences. Only stable column IDs and pixel widths
//! belong here, never a rendered subject, repository path or alias.
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

const INVALID: &str = "Choose a valid log layout with at least one information column.";

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
enum Column {
    Graph,
    Subject,
    Author,
    Commit,
    Date,
    Committer,
    AuthorTime,
    CommitTime,
    Source,
    Refs,
    FullSha,
}

impl Column {
    fn accepts(self, width: u16) -> bool {
        let minimum = match self {
            Self::Graph | Self::Commit | Self::Committer | Self::Source | Self::Refs => 88,
            Self::Subject => 175,
            Self::Author => 75,
            Self::Date => 104,
            Self::AuthorTime | Self::CommitTime => 140,
            Self::FullSha => 100,
        };
        let maximum = if self == Self::Subject { 4000 } else { 1600 };
        (minimum..=maximum).contains(&width)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ColumnLayout {
    version: u8,
    order: [Column; 11],
    visible: Vec<Column>,
    #[serde(deserialize_with = "read_widths")]
    widths: BTreeMap<Column, u16>,
}

impl ColumnLayout {
    pub fn validate(&self) -> Result<(), String> {
        let unique = |ids: &[Column]| ids.iter().enumerate().all(|(i, id)| !ids[..i].contains(id));
        // A hidden column keeps its position and manual width. Source and
        // graph alone cannot tell a user which commit is selected.
        if self.version != 1
            || !unique(&self.order)
            || self.visible.len() > self.order.len()
            || !unique(&self.visible)
            || !self
                .visible
                .iter()
                .any(|id| !matches!(id, Column::Graph | Column::Source))
            || self.widths.iter().any(|(&id, &width)| !id.accepts(width))
        {
            return Err(INVALID.into());
        }
        Ok(())
    }
}

// A regular map deserializer silently keeps the last value of repeated keys.
fn read_widths<'de, D: serde::Deserializer<'de>>(
    input: D,
) -> Result<BTreeMap<Column, u16>, D::Error> {
    struct Widths;
    impl<'de> serde::de::Visitor<'de> for Widths {
        type Value = BTreeMap<Column, u16>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("log column widths")
        }

        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut map: A,
        ) -> Result<Self::Value, A::Error> {
            let mut values = BTreeMap::new();
            while let Some((id, width)) = map.next_entry()? {
                if values.insert(id, width).is_some() {
                    return Err(serde::de::Error::custom(INVALID));
                }
            }
            Ok(values)
        }
    }
    input.deserialize_map(Widths)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn layout() -> Value {
        json!({
            "version": 1,
            "order": ["Graph","Subject","Author","Commit","Date","Committer","AuthorTime","CommitTime","Source","Refs","FullSha"],
            "visible": ["Graph","Subject","Author","Commit","Date"],
            "widths": {}
        })
    }

    fn accepted(value: Value) -> bool {
        serde_json::from_value::<ColumnLayout>(value).is_ok_and(|layout| layout.validate().is_ok())
    }

    #[test]
    fn round_trip_keeps_hidden_widths_and_display_order() {
        let mut raw = layout();
        assert!(accepted(raw.clone()));
        raw["order"].as_array_mut().unwrap().reverse();
        raw["visible"] = json!(["FullSha", "Refs", "Source"]);
        raw["widths"] = json!({"Author": 125, "Subject": 4000, "FullSha": 1600});
        let saved: ColumnLayout = serde_json::from_value(raw.clone()).unwrap();
        saved.validate().unwrap();
        assert_eq!(serde_json::to_value(saved).unwrap(), raw);
        assert!(serde_json::from_value::<Option<ColumnLayout>>(Value::Null)
            .unwrap()
            .is_none());
    }

    #[test]
    fn rejects_unknown_fields_missing_or_repeated_ids_and_empty_information() {
        for invalid in [
            json!([]),
            json!(["Source", "Graph"]),
            json!(["Subject", "Subject"]),
            json!(["Other"]),
        ] {
            let mut raw = layout();
            raw["visible"] = invalid;
            assert!(!accepted(raw));
        }
        let mut raw = layout();
        raw["version"] = json!(2);
        assert!(!accepted(raw));
        let mut raw = layout();
        raw["order"][2] = json!("Graph");
        assert!(!accepted(raw));
        let mut raw = layout();
        raw["order"].as_array_mut().unwrap().pop();
        assert!(!accepted(raw));
        let mut raw = layout();
        raw["path"] = json!("unexpected");
        assert!(!accepted(raw));
    }

    #[test]
    fn width_limits_match_the_shared_web_table() {
        let mut raw = layout();
        let columns = raw["order"].as_array().unwrap().clone();
        for (id, min) in columns
            .iter()
            .zip([88, 175, 75, 88, 104, 88, 140, 140, 88, 88, 100])
        {
            let name = id.as_str().unwrap();
            let max = if name == "Subject" { 4000 } else { 1600 };
            for (width, valid) in [(min - 1, false), (min, true), (max, true), (max + 1, false)] {
                raw["widths"][name] = json!(width);
                assert_eq!(accepted(raw.clone()), valid, "{name}: {width}");
            }
            raw["widths"] = json!({});
        }
        for invalid in [json!(-1), json!(400.5), json!("400"), Value::Null] {
            raw["widths"]["Subject"] = invalid;
            assert!(!accepted(raw.clone()));
        }
        raw["widths"] = json!({"Unknown":400});
        assert!(!accepted(raw));
        let duplicate = layout()
            .to_string()
            .replace("{}", r#"{"Author":100,"Author":125}"#);
        assert!(serde_json::from_str::<ColumnLayout>(&duplicate).is_err());
    }
}
