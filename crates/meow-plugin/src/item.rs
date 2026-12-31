use meow_contract::{
    DYE_ITEM_PREFIX, ItemData, ItemDetail, MAP_ITEM_PREFIX, detailed_item_name, item_details,
    item_name,
};

pub use meow_contract::ItemLock;

const NAMESPACE: &str = "minecraft:";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Item(pub(crate) ItemData);

impl Item {
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self(ItemData {
            name: name.into(),
            count: 1,
            display_name: None,
            unbreakable: false,
            enchantments: Vec::new(),
        })
    }

    #[must_use]
    pub fn map(name: impl Into<String>) -> Self {
        Self::new(format!("{MAP_ITEM_PREFIX}{}", name.into()))
    }

    #[must_use]
    pub fn count(mut self, count: u16) -> Self {
        self.0.count = count;
        self
    }

    #[must_use]
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.0.display_name = Some(name.into());
        self
    }

    #[must_use]
    pub fn unbreakable(mut self) -> Self {
        self.0.unbreakable = true;
        self
    }

    #[must_use]
    pub fn enchant(mut self, name: impl Into<String>, level: u8) -> Self {
        self.0.enchantments.push((name.into(), level));
        self
    }

    #[must_use]
    pub fn lore<L: Into<String>>(self, lines: impl IntoIterator<Item = L>) -> Self {
        self.with_detail(ItemDetail::Lore(
            lines.into_iter().map(Into::into).collect(),
        ))
    }

    #[must_use]
    pub fn locked(self, mode: ItemLock) -> Self {
        self.with_detail(ItemDetail::Lock(mode))
    }

    #[must_use]
    pub fn can_destroy(self, blocks: &[&str]) -> Self {
        self.with_detail(ItemDetail::CanDestroy(
            blocks.iter().map(|block| (*block).to_owned()).collect(),
        ))
    }

    #[must_use]
    pub fn can_place_on(self, blocks: &[&str]) -> Self {
        self.with_detail(ItemDetail::CanPlaceOn(
            blocks.iter().map(|block| (*block).to_owned()).collect(),
        ))
    }

    fn with_detail(mut self, detail: ItemDetail) -> Self {
        let (base, encoded) = item_name(&self.0.name);
        let mut details = encoded.and_then(item_details).unwrap_or_default();
        details.retain(|old| std::mem::discriminant(old) != std::mem::discriminant(&detail));
        details.push(detail);
        if let Some(name) = detailed_item_name(base, &details) {
            self.0.name = name;
        }
        self
    }

    pub fn dyed(mut self, [red, green, blue]: [u8; 3]) -> Self {
        let (name, details) = item_name(&self.0.name);
        if name.starts_with(MAP_ITEM_PREFIX) {
            return self;
        }
        let base = undye(name);
        let dye = format!("{DYE_ITEM_PREFIX}{red:02x}{green:02x}{blue:02x}:{base}");
        self.0.name = match details {
            Some(details) => format!(
                "{}:{details}:{dye}",
                meow_contract::ITEM_DETAILS_PREFIX.trim_end_matches(':')
            ),
            None => dye,
        };
        self
    }

    #[must_use]
    pub fn name(&self) -> &str {
        let (name, _) = item_name(&self.0.name);
        if name.starts_with(MAP_ITEM_PREFIX) {
            return "filled_map";
        }
        let name = undye(name);
        name.strip_prefix(NAMESPACE).unwrap_or(name)
    }

    #[must_use]
    pub fn is(&self, name: &str) -> bool {
        self.name() == name.strip_prefix(NAMESPACE).unwrap_or(name)
    }
}

impl From<&str> for Item {
    fn from(name: &str) -> Self {
        Self::new(name)
    }
}

impl From<String> for Item {
    fn from(name: String) -> Self {
        Self::new(name)
    }
}

impl From<&String> for Item {
    fn from(name: &String) -> Self {
        Self::new(name)
    }
}

pub trait SlotItem {
    fn into_slot(self) -> Option<ItemData>;
}

impl SlotItem for Item {
    fn into_slot(self) -> Option<ItemData> {
        Some(self.0)
    }
}

impl SlotItem for &str {
    fn into_slot(self) -> Option<ItemData> {
        Some(Item::new(self).0)
    }
}

impl SlotItem for String {
    fn into_slot(self) -> Option<ItemData> {
        Some(Item::new(self).0)
    }
}

impl SlotItem for &String {
    fn into_slot(self) -> Option<ItemData> {
        Some(Item::new(self).0)
    }
}

impl SlotItem for Option<Item> {
    fn into_slot(self) -> Option<ItemData> {
        self.map(|item| item.0)
    }
}

fn undye(name: &str) -> &str {
    let Some(rest) = name.strip_prefix(DYE_ITEM_PREFIX) else {
        return name;
    };
    match rest.split_once(':') {
        Some((hex, item)) if hex.len() == 6 => item,
        _ => name,
    }
}
