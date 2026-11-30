//! Settings for the `part_menus` section of `qol.json`.

use std::{fmt, num::NonZeroU32};

use serde::{
    de::{self, Deserializer, Visitor},
    Deserialize, Serialize,
};

use super::{OneOrMany, ShopPart};

/// One custom part menu: a shop bar (and optional shipworks button) plus the parts it offers.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PartMenuConfig {
    /// `m_oid` of the shop bar / constructor button.
    ///
    /// The oid must exist in `parts.seria` and have a record in `OL.seria`.
    /// That record supplies the icon and name.
    /// A vanilla bar oid (`ITEM_HULL`, `ITEM_ARMOR`, `ITEM_FUEL`, `ITEM_AMMO` or `ITEM_LEG`) is rejected, because adding parts to a vanilla bar is not supported.
    pub bar: String,
    /// Parts offered by the menu, in order.
    ///
    /// A bare string costs one resource unit.
    /// The object form accepts an explicit `cost`:
    ///
    /// ```json
    /// "parts": ["MDL_QUARTERS_01", { "oid": "MDL_GENERATOR_01", "cost": 2 }]
    /// ```
    #[serde(default)]
    pub parts: Vec<PartMenuPart>,
    /// Which resource the menu spends.
    ///
    /// Omitted means a new custom resource.
    /// `"none"` disables resource gating (the parts cost money only).
    /// `"custom"` forces a new custom resource.
    /// `"hull"`, `"armor"`, `"fuel"`, `"ammo"`, `"leg"` or the matching numeric id (`10`, `20`, `30`, `40`, `50`) name a vanilla resource, and the purchase spends that vanilla bar's stock instead of this menu's bar.
    /// An unused id in `61..=98` reserves a specific custom resource id.
    #[serde(default)]
    pub resource: Option<PartMenuResource>,
    /// Spawn rules, one object or an array of objects.
    ///
    /// Every field is a [`ShopPart`] field, with the same meaning and the same defaults.
    /// The first rule whose `city_types` matches the current city is used; an empty list matches every city type.
    /// For a new bar `min_parts`/`max_parts` are its starting stock and `probability` decides whether it appears.
    #[serde(default, deserialize_with = "deserialize_rules")]
    pub rules: Vec<ShopPart>,
}

/// One part inside a [`PartMenuConfig`].
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PartMenuPart {
    /// A part id.
    ///
    /// A bare part id costs one resource unit.
    Name(String),
    /// A part id with an explicit resource cost.
    Detailed {
        /// Part id (`m_oid` in `parts.seria`).
        oid: String,
        /// Resource units one copy costs.
        /// It must be at least 1.
        #[serde(default = "default_menu_cost")]
        cost: NonZeroU32,
    },
}

impl PartMenuPart {
    /// Returns the part id and its explicit resource cost, if one was given.
    #[must_use]
    pub fn oid_and_cost(&self) -> (&str, Option<NonZeroU32>) {
        match self {
            Self::Name(oid) => (oid, None),
            Self::Detailed { oid, cost } => (oid, Some(*cost)),
        }
    }
}

/// The resource a [`PartMenuConfig`] spends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartMenuResource {
    /// No resource gating; the parts cost money only.
    None,
    /// A new custom resource allocated at startup.
    Custom,
    /// A vanilla resource id: `10` hull, `20` armor, `30` fuel, `40` ammo, `50` leg.
    Vanilla(u32),
    /// A specific unused custom resource id.
    CustomId(u32),
}

impl<'de> Deserialize<'de> for PartMenuResource {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct ResourceVisitor;

        impl Visitor<'_> for ResourceVisitor {
            type Value = PartMenuResource;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("a part-menu resource name or id")
            }

            fn visit_str<E>(self, value: &str) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                match value.to_ascii_lowercase().as_str() {
                    "none" => Ok(PartMenuResource::None),
                    "custom" => Ok(PartMenuResource::Custom),
                    "hull" => Ok(PartMenuResource::Vanilla(10)),
                    "armor" => Ok(PartMenuResource::Vanilla(20)),
                    "fuel" => Ok(PartMenuResource::Vanilla(30)),
                    "ammo" => Ok(PartMenuResource::Vanilla(40)),
                    "leg" => Ok(PartMenuResource::Vanilla(50)),
                    _ => Err(E::custom(format!("unknown part-menu resource \"{value}\""))),
                }
            }

            fn visit_u64<E>(self, value: u64) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                let id = u32::try_from(value)
                    .map_err(|_| E::custom("part-menu resource id is too large"))?;
                match id {
                    10 | 20 | 30 | 40 | 50 => Ok(PartMenuResource::Vanilla(id)),
                    61..=98 => Ok(PartMenuResource::CustomId(id)),
                    _ => Err(E::custom(format!(
                        "part-menu resource id {id} is not a vanilla id and is outside 61..=98"
                    ))),
                }
            }
        }

        deserializer.deserialize_any(ResourceVisitor)
    }
}

impl Serialize for PartMenuResource {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        match self {
            Self::None => serializer.serialize_str("none"),
            Self::Custom => serializer.serialize_str("custom"),
            Self::Vanilla(id) | Self::CustomId(id) => serializer.serialize_u32(*id),
        }
    }
}

/// Accepts one rule or an array of rules.
fn deserialize_rules<'de, D>(deserializer: D) -> Result<Vec<ShopPart>, D::Error>
where
    D: Deserializer<'de>,
{
    let raw: Option<OneOrMany<ShopPart>> = Option::deserialize(deserializer)?;
    Ok(raw.map_or_else(Vec::new, OneOrMany::into_vec))
}

fn default_menu_cost() -> NonZeroU32 {
    NonZeroU32::new(1).expect("1 is nonzero")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_costs_resources_and_single_or_multiple_rules_are_read() {
        let config: PartMenuConfig = serde_json::from_str(
            r#"{
                "bar": "ITEM_PAPERS",
                "parts": ["MDL_QUARTERS_01", { "oid": "MDL_GENERATOR_01", "cost": 2 }],
                "resource": "custom",
                "rules": { "probability": 0.5, "min_parts": 4, "max_parts": 12, "city_types": [3] }
            }"#,
        )
        .unwrap();

        assert_eq!(config.bar, "ITEM_PAPERS");
        assert_eq!(config.parts.len(), 2);
        assert_eq!(config.parts[0].oid_and_cost(), ("MDL_QUARTERS_01", None));
        assert_eq!(
            config.parts[1].oid_and_cost(),
            ("MDL_GENERATOR_01", NonZeroU32::new(2))
        );
        assert_eq!(config.resource, Some(PartMenuResource::Custom));
        assert_eq!(config.rules.len(), 1);
        assert_eq!(config.rules[0].probability, 0.5);
        assert_eq!(config.rules[0].min_parts, 4);
        assert_eq!(config.rules[0].max_parts, 12);
        assert_eq!(config.rules[0].city_types, vec![3]);

        let config: PartMenuConfig = serde_json::from_str(
            r#"{
                "bar": "ITEM_PARTS",
                "rules": [
                    { "probability": 1.0 },
                    { "probability": 0.25, "city_types": [7] }
                ]
            }"#,
        )
        .unwrap();

        assert!(config.resource.is_none());
        assert_eq!(config.rules.len(), 2);
        assert_eq!(config.rules[1].probability, 0.25);
        assert_eq!(config.rules[1].city_types, vec![7]);
    }

    #[test]
    fn omitted_rules_and_parts_deserialize_as_empty() {
        let config: PartMenuConfig = serde_json::from_str(r#"{ "bar": "ITEM_PAPERS" }"#).unwrap();

        assert!(config.rules.is_empty());
        assert!(config.parts.is_empty());
    }

    #[test]
    fn resource_accepts_a_name_or_an_id() {
        let parse = |text: &str| -> PartMenuResource {
            serde_json::from_str::<PartMenuConfig>(text)
                .unwrap()
                .resource
                .expect("resource is set")
        };

        assert_eq!(
            parse(r#"{ "bar": "B", "resource": "none" }"#),
            PartMenuResource::None
        );
        assert_eq!(
            parse(r#"{ "bar": "B", "resource": "hull" }"#),
            PartMenuResource::Vanilla(10)
        );
        assert_eq!(
            parse(r#"{ "bar": "B", "resource": 40 }"#),
            PartMenuResource::Vanilla(40)
        );
        assert_eq!(
            parse(r#"{ "bar": "B", "resource": 75 }"#),
            PartMenuResource::CustomId(75)
        );
    }
}
