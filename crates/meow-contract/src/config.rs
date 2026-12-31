use std::fmt;

use serde::de::{self, MapAccess, SeqAccess, Visitor};
use serde::ser::{SerializeMap, SerializeSeq};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

pub const MAX_CONFIG_DEPTH: usize = 32;
const TOML_DATE: &str = "$__toml_private_datetime";

#[derive(Clone, Debug, Default, PartialEq)]
pub enum ConfigValue {
    #[default]
    Empty,
    Bool(bool),
    Integer(i64),
    Decimal(f64),
    Text(String),
    List(Vec<ConfigValue>),
    Table(Vec<(String, ConfigValue)>),
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub enum ConfigNode {
    Empty,
    Bool(bool),
    Integer(i64),
    Decimal(f64),
    Text(String),
    List(u32),
    Table(Vec<String>),
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ConfigPlace {
    pub file: String,
    pub path: String,
}

impl ConfigValue {
    #[must_use]
    pub fn into_nodes(self) -> Vec<ConfigNode> {
        let mut nodes = Vec::new();
        self.add_to(&mut nodes);
        nodes
    }

    fn add_to(self, nodes: &mut Vec<ConfigNode>) {
        match self {
            Self::Empty => nodes.push(ConfigNode::Empty),
            Self::Bool(value) => nodes.push(ConfigNode::Bool(value)),
            Self::Integer(value) => nodes.push(ConfigNode::Integer(value)),
            Self::Decimal(value) => nodes.push(ConfigNode::Decimal(value)),
            Self::Text(value) => nodes.push(ConfigNode::Text(value)),
            Self::List(values) => {
                nodes.push(ConfigNode::List(
                    u32::try_from(values.len()).unwrap_or(u32::MAX),
                ));
                for value in values {
                    value.add_to(nodes);
                }
            }
            Self::Table(entries) => {
                let (names, values): (Vec<String>, Vec<Self>) = entries.into_iter().unzip();
                nodes.push(ConfigNode::Table(names));
                for value in values {
                    value.add_to(nodes);
                }
            }
        }
    }

    #[must_use]
    pub fn from_nodes(nodes: Vec<ConfigNode>) -> Option<Self> {
        let mut nodes = nodes.into_iter();
        let value = Self::next_from(&mut nodes, 0)?;
        nodes.next().is_none().then_some(value)
    }

    fn next_from(nodes: &mut impl Iterator<Item = ConfigNode>, depth: usize) -> Option<Self> {
        if depth > MAX_CONFIG_DEPTH {
            return None;
        }
        Some(match nodes.next()? {
            ConfigNode::Empty => Self::Empty,
            ConfigNode::Bool(value) => Self::Bool(value),
            ConfigNode::Integer(value) => Self::Integer(value),
            ConfigNode::Decimal(value) => Self::Decimal(value),
            ConfigNode::Text(value) => Self::Text(value),
            ConfigNode::List(length) => {
                let values = (0..length).map(|_| Self::next_from(nodes, depth + 1));
                Self::List(values.collect::<Option<_>>()?)
            }
            ConfigNode::Table(names) => {
                let mut entries: Vec<(String, Self)> = Vec::with_capacity(names.len());
                for name in names {
                    entries.push((name, Self::next_from(nodes, depth + 1)?));
                }
                Self::Table(entries)
            }
        })
    }
}

impl Serialize for ConfigValue {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Empty => serializer.serialize_unit(),
            Self::Bool(value) => serializer.serialize_bool(*value),
            Self::Integer(value) => serializer.serialize_i64(*value),
            Self::Decimal(value) => serializer.serialize_f64(*value),
            Self::Text(value) => serializer.serialize_str(value),
            Self::List(values) => {
                let mut list = serializer.serialize_seq(Some(values.len()))?;
                for value in values {
                    list.serialize_element(value)?;
                }
                list.end()
            }
            Self::Table(entries) => {
                let mut table = serializer.serialize_map(Some(entries.len()))?;
                for (name, value) in entries {
                    table.serialize_entry(name, value)?;
                }
                table.end()
            }
        }
    }
}

impl<'de> Deserialize<'de> for ConfigValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(AnyValue)
    }
}

struct AnyValue;

impl<'de> Visitor<'de> for AnyValue {
    type Value = ConfigValue;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("a number, a text, true, false, a list, or a table")
    }

    fn visit_bool<E>(self, value: bool) -> Result<ConfigValue, E> {
        Ok(ConfigValue::Bool(value))
    }

    fn visit_i64<E>(self, value: i64) -> Result<ConfigValue, E> {
        Ok(ConfigValue::Integer(value))
    }

    fn visit_u64<E: de::Error>(self, value: u64) -> Result<ConfigValue, E> {
        let value = i64::try_from(value);
        value
            .map(ConfigValue::Integer)
            .map_err(|_| E::custom("a whole number is too large"))
    }

    fn visit_f64<E>(self, value: f64) -> Result<ConfigValue, E> {
        Ok(ConfigValue::Decimal(value))
    }

    fn visit_str<E>(self, value: &str) -> Result<ConfigValue, E> {
        Ok(ConfigValue::Text(value.to_owned()))
    }

    fn visit_string<E>(self, value: String) -> Result<ConfigValue, E> {
        Ok(ConfigValue::Text(value))
    }

    fn visit_unit<E>(self) -> Result<ConfigValue, E> {
        Ok(ConfigValue::Empty)
    }

    fn visit_none<E>(self) -> Result<ConfigValue, E> {
        Ok(ConfigValue::Empty)
    }

    fn visit_some<D: Deserializer<'de>>(self, value: D) -> Result<ConfigValue, D::Error> {
        ConfigValue::deserialize(value)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut list: A) -> Result<ConfigValue, A::Error> {
        let mut values = Vec::new();
        while let Some(value) = list.next_element()? {
            values.push(value);
        }
        Ok(ConfigValue::List(values))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut table: A) -> Result<ConfigValue, A::Error> {
        let mut entries: Vec<(String, ConfigValue)> = Vec::new();
        while let Some((name, value)) = table.next_entry::<String, ConfigValue>()? {
            if name == TOML_DATE {
                return Ok(value);
            }
            entries.push((name, value));
        }
        Ok(ConfigValue::Table(entries))
    }
}
