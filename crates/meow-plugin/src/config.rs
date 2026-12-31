use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use meow_contract::{ConfigPlace, Order, Question, Reply};

pub use meow_contract::ConfigValue;

use crate::wire::{ask, order};
use crate::world::Position;

thread_local! {
    static STARTED: RefCell<BTreeSet<&'static str>> = const { RefCell::new(BTreeSet::new()) };
}

#[derive(Clone, Copy, Debug)]
pub struct Config {
    file: &'static str,
    first: Option<&'static str>,
}

#[must_use]
pub const fn config(file: &'static str) -> Config {
    Config { file, first: None }
}

#[must_use]
pub const fn config_from(file: &'static str, first: &'static str) -> Config {
    Config {
        file,
        first: Some(first),
    }
}

impl Config {
    #[must_use]
    pub fn get<T: FromConfig>(&self, path: &str) -> Option<T> {
        match ask(Question::ReadConfig(self.place(path))) {
            Reply::Config(nodes) => T::from_config(ConfigValue::from_nodes(nodes)?),
            _ => None,
        }
    }

    #[must_use]
    pub fn has(&self, path: &str) -> bool {
        matches!(
            ask(Question::HasConfig(self.place(path))),
            Reply::Bool(true)
        )
    }

    #[must_use]
    pub fn names(&self, path: &str) -> Vec<String> {
        match ask(Question::ConfigNames(self.place(path))) {
            Reply::Names(names) => names,
            _ => Vec::new(),
        }
    }

    pub fn set(&self, path: &str, value: impl IntoConfig) {
        let nodes = value.into_config().into_nodes();
        order(Order::ChangeConfig(self.place(path), nodes));
    }

    pub fn remove(&self, path: &str) {
        order(Order::ChangeConfig(self.place(path), Vec::new()));
    }

    fn place(&self, path: &str) -> ConfigPlace {
        if let Some(first) = self.first
            && STARTED.with_borrow_mut(|started| started.insert(self.file))
        {
            order(Order::StartConfig(self.file.to_owned(), first.to_owned()));
        }
        ConfigPlace {
            file: self.file.to_owned(),
            path: path.to_owned(),
        }
    }
}

pub trait FromConfig: Sized {
    fn from_config(value: ConfigValue) -> Option<Self>;
}

pub trait IntoConfig {
    fn into_config(self) -> ConfigValue;
}

impl FromConfig for ConfigValue {
    fn from_config(value: ConfigValue) -> Option<Self> {
        Some(value)
    }
}

impl IntoConfig for ConfigValue {
    fn into_config(self) -> ConfigValue {
        self
    }
}

impl FromConfig for bool {
    fn from_config(value: ConfigValue) -> Option<Self> {
        match value {
            ConfigValue::Bool(value) => Some(value),
            _ => None,
        }
    }
}

impl IntoConfig for bool {
    fn into_config(self) -> ConfigValue {
        ConfigValue::Bool(self)
    }
}

macro_rules! whole_numbers {
    ($($number:ty),+) => {$(
        impl FromConfig for $number {
            fn from_config(value: ConfigValue) -> Option<Self> {
                match value {
                    ConfigValue::Integer(value) => value.try_into().ok(),
                    _ => None,
                }
            }
        }

        impl IntoConfig for $number {
            fn into_config(self) -> ConfigValue {
                ConfigValue::Integer(self.into())
            }
        }
    )+};
}

whole_numbers!(i8, u8, i16, u16, i32, u32, i64);

impl FromConfig for f64 {
    #[allow(clippy::cast_precision_loss)]
    fn from_config(value: ConfigValue) -> Option<Self> {
        match value {
            ConfigValue::Decimal(value) => Some(value),
            ConfigValue::Integer(value) => Some(value as Self),
            _ => None,
        }
    }
}

impl IntoConfig for f64 {
    fn into_config(self) -> ConfigValue {
        ConfigValue::Decimal(self)
    }
}

impl FromConfig for f32 {
    #[allow(clippy::cast_possible_truncation)]
    fn from_config(value: ConfigValue) -> Option<Self> {
        f64::from_config(value).map(|value| value as Self)
    }
}

impl IntoConfig for f32 {
    fn into_config(self) -> ConfigValue {
        let shortest = self.to_string().parse();
        ConfigValue::Decimal(shortest.unwrap_or_else(|_| f64::from(self)))
    }
}

impl FromConfig for String {
    fn from_config(value: ConfigValue) -> Option<Self> {
        match value {
            ConfigValue::Text(value) => Some(value),
            _ => None,
        }
    }
}

impl IntoConfig for String {
    fn into_config(self) -> ConfigValue {
        ConfigValue::Text(self)
    }
}

impl IntoConfig for &String {
    fn into_config(self) -> ConfigValue {
        ConfigValue::Text(self.clone())
    }
}

impl IntoConfig for &str {
    fn into_config(self) -> ConfigValue {
        ConfigValue::Text(self.to_owned())
    }
}

impl<T: FromConfig> FromConfig for Vec<T> {
    fn from_config(value: ConfigValue) -> Option<Self> {
        match value {
            ConfigValue::List(values) => values.into_iter().map(T::from_config).collect(),
            _ => None,
        }
    }
}

impl<T: IntoConfig> IntoConfig for Vec<T> {
    fn into_config(self) -> ConfigValue {
        ConfigValue::List(self.into_iter().map(T::into_config).collect())
    }
}

impl<T: FromConfig, const COUNT: usize> FromConfig for [T; COUNT] {
    fn from_config(value: ConfigValue) -> Option<Self> {
        Vec::from_config(value)?.try_into().ok()
    }
}

impl<T: IntoConfig, const COUNT: usize> IntoConfig for [T; COUNT] {
    fn into_config(self) -> ConfigValue {
        ConfigValue::List(self.into_iter().map(T::into_config).collect())
    }
}

impl FromConfig for Position {
    fn from_config(value: ConfigValue) -> Option<Self> {
        <[f32; 3]>::from_config(value).map(Self::from)
    }
}

impl IntoConfig for Position {
    fn into_config(self) -> ConfigValue {
        [self.x, self.y, self.z].into_config()
    }
}

impl<T: IntoConfig> IntoConfig for Option<T> {
    fn into_config(self) -> ConfigValue {
        self.map_or(ConfigValue::Empty, T::into_config)
    }
}

impl<T: FromConfig> FromConfig for BTreeMap<String, T> {
    fn from_config(value: ConfigValue) -> Option<Self> {
        let ConfigValue::Table(entries) = value else {
            return None;
        };
        let entries = entries.into_iter();
        entries
            .map(|(name, value)| Some((name, T::from_config(value)?)))
            .collect()
    }
}

impl<N: Into<String>, T: IntoConfig> IntoConfig for BTreeMap<N, T> {
    fn into_config(self) -> ConfigValue {
        let entries = self.into_iter();
        let entries = entries.map(|(name, value)| (name.into(), value.into_config()));
        ConfigValue::Table(entries.collect())
    }
}
