//! Settings for the `part_menus` section of `shops.json`.

use serde::{de::Deserializer, Deserialize, Serialize};

use super::{OneOrMany, ShopPart};

/// One custom part menu: a city shop bar plus the parts it offers.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PartMenuConfig {
    /// `m_oid` of the shop bar.
    ///
    /// The oid must exist in `parts.seria` and have a record in `OL.seria`.
    /// That record supplies the icon and name.
    /// A vanilla resource bar oid (`ITEM_HULL`, `ITEM_ARMOR`, `ITEM_FUEL`, `ITEM_AMMO` or `ITEM_LEG`) extends that existing bar instead of creating a new one: the game's bar keeps its native stock and the flyout offers the vanilla library parts plus the configured parts.
    pub bar: String,
    /// Parts offered by the menu, in order.
    ///
    /// Each entry is a part `m_oid`.
    /// The part's own `m_resources` entries in `OL.seria` decide what its purchase spends.
    #[serde(default)]
    pub parts: Vec<String>,
    /// Which resource the menu spends.
    ///
    /// For a new bar, omitted means a new custom resource.
    /// For a vanilla resource bar, omitted (or `"custom"`) uses that bar's own vanilla resource.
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
    /// For a vanilla bar `probability` and `city_types` decide whether the configured parts are added in that city; its stock stays the game's native bar stock.
    #[serde(default, deserialize_with = "deserialize_rules")]
    pub rules: Vec<ShopPart>,
}

/// The resource a [`PartMenuConfig`] spends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "ResourceWire", into = "ResourceWire")]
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

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum ResourceWire {
    Name(String),
    Id(u32),
}

impl TryFrom<ResourceWire> for PartMenuResource {
    type Error = String;

    fn try_from(wire: ResourceWire) -> Result<Self, Self::Error> {
        match wire {
            ResourceWire::Name(value) => match value.to_ascii_lowercase().as_str() {
                "none" => Ok(Self::None),
                "custom" => Ok(Self::Custom),
                "hull" => Ok(Self::Vanilla(10)),
                "armor" => Ok(Self::Vanilla(20)),
                "fuel" => Ok(Self::Vanilla(30)),
                "ammo" => Ok(Self::Vanilla(40)),
                "leg" => Ok(Self::Vanilla(50)),
                _ => Err(format!("unknown part-menu resource \"{value}\"")),
            },
            ResourceWire::Id(id @ (10 | 20 | 30 | 40 | 50)) => Ok(Self::Vanilla(id)),
            ResourceWire::Id(id @ 61..=98) => Ok(Self::CustomId(id)),
            ResourceWire::Id(id) => Err(format!(
                "part-menu resource id {id} is not a vanilla id and is outside 61..=98"
            )),
        }
    }
}

impl From<PartMenuResource> for ResourceWire {
    fn from(value: PartMenuResource) -> Self {
        match value {
            PartMenuResource::None => Self::Name("none".to_string()),
            PartMenuResource::Custom => Self::Name("custom".to_string()),
            PartMenuResource::Vanilla(id) | PartMenuResource::CustomId(id) => Self::Id(id),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_resources_and_single_or_multiple_rules_are_read() {
        let config: PartMenuConfig = serde_json::from_str(
            r#"{
                "bar": "ITEM_PAPERS",
                "parts": ["MDL_QUARTERS_01", "MDL_GENERATOR_01"],
                "resource": "custom",
                "rules": { "probability": 0.5, "min_parts": 4, "max_parts": 12, "city_types": [3] }
            }"#,
        )
        .unwrap();

        assert_eq!(config.bar, "ITEM_PAPERS");
        assert_eq!(config.parts, ["MDL_QUARTERS_01", "MDL_GENERATOR_01"]);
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
