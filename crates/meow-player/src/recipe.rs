use std::sync::Arc;

use meow_binary::Reader;
use meow_nbt::{NbtEncoding, NbtTag};
use meow_protocol::{
    BrewingRecipe, CraftingData, CraftingRecipe, ItemStack, RecipeIngredient, RecipeShape,
    SmithingRecipe, SpawnCatalog,
};
use thiserror::Error;

use crate::inventory::GRID_SLOTS;
use crate::station::Station;
use crate::stored_item::item_with_data;

const GRID_SIDE: u8 = 3;
const SMALL_GRID_SIDE: u8 = 2;
const MAX_RESULTS: usize = 9;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Ingredient {
    Item { name: String, data: Option<i16> },
    Tag(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Product {
    pub name: String,
    pub count: u8,
    pub data: i16,
    pub nbt: Option<NbtTag>,
}

impl Product {
    #[must_use]
    pub fn new(name: impl Into<String>, count: u8) -> Self {
        Self {
            name: name.into(),
            count,
            data: 0,
            nbt: None,
        }
    }

    #[must_use]
    pub fn with_network_nbt(mut self, bytes: &[u8]) -> Option<Self> {
        let mut reader = Reader::new(bytes);
        let (_, tag) = meow_nbt::decode(&mut reader, NbtEncoding::NetworkLittleEndian).ok()?;
        tag.as_compound()?;
        if reader.remaining() != 0 {
            return None;
        }
        self.nbt = Some(tag);
        Some(self)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Recipe {
    Shaped {
        name: String,
        width: u8,
        height: u8,
        is_mirrored: bool,
        ingredients: Vec<Option<Ingredient>>,
        results: Vec<Product>,
        priority: i32,
    },
    Shapeless {
        name: String,
        ingredients: Vec<Ingredient>,
        results: Vec<Product>,
        priority: i32,
    },
    Smelting {
        name: String,
        station: Station,
        ingredient: Ingredient,
        result: Product,
    },
    Smithing {
        name: String,
        base: Ingredient,
        addition: Ingredient,
        template: Ingredient,
        result: Option<Product>,
    },
    Brewing {
        name: String,
        input: Ingredient,
        reagent: Ingredient,
        result: Product,
    },
    Stonecutting {
        name: String,
        ingredient: Ingredient,
        result: Product,
        priority: i32,
    },
}

#[derive(Clone, Debug, Eq, Error, PartialEq)]
#[error("the recipe {recipe} {reason}")]
pub struct RecipeError {
    pub recipe: String,
    pub reason: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum KnownIngredient {
    Item { network_id: i32, data: Option<u32> },
    Tag(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct KnownRecipe {
    pub station: Station,
    pub shape: Option<RecipeShape>,
    pub ingredients: Vec<Option<KnownIngredient>>,
    pub results: Vec<ItemStack>,
}

impl KnownRecipe {
    pub(crate) fn fits(&self, station: Station) -> bool {
        if matches!(self.station, Station::SmithingTable | Station::Stonecutter) {
            return station == self.station;
        }
        let is_small = self.shape.map_or(
            self.ingredients.len() <= Station::Inventory.grid_slots(),
            |shape| shape.width <= SMALL_GRID_SIDE && shape.height <= SMALL_GRID_SIDE,
        );
        self.station == Station::CraftingTable
            && (station == Station::CraftingTable || (station == Station::Inventory && is_small))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RecipeBook {
    recipes: Vec<KnownRecipe>,
    packet: Arc<CraftingData>,
}

impl RecipeBook {
    pub fn new(recipes: Vec<Recipe>, catalog: &SpawnCatalog) -> Result<Self, RecipeError> {
        let mut known = Vec::with_capacity(recipes.len());
        let mut shown = Vec::with_capacity(recipes.len());
        let mut smithing = Vec::new();
        let mut brewing = Vec::new();
        for (network_id, recipe) in (1..).zip(recipes) {
            let described = Described::from(recipe);
            let refuse = |reason: String| RecipeError {
                recipe: described.name.clone(),
                reason,
            };
            let recipe = described.known_in(catalog).map_err(refuse)?;
            let ingredients: Vec<_> = described.ingredients.iter().map(shown_ingredient).collect();
            let block = recipe.station.recipe_block().to_owned();
            match (recipe.station, ingredients.as_slice()) {
                (Station::SmithingTable, [base, addition, template]) => {
                    smithing.push(SmithingRecipe {
                        network_id,
                        template: template.clone(),
                        base: base.clone(),
                        addition: addition.clone(),
                        result: recipe.results.first().cloned(),
                        block,
                        name: described.name,
                    });
                }
                (Station::BrewingStand, _) => brewing.extend(brewing_recipe(&recipe)),
                _ => shown.push(CraftingRecipe {
                    network_id,
                    shape: recipe.shape,
                    ingredients,
                    results: recipe.results.clone(),
                    block,
                    priority: described.priority,
                    name: described.name,
                }),
            }
            known.push(recipe);
        }
        Ok(Self {
            recipes: known,
            packet: Arc::new(CraftingData {
                recipes: shown,
                smithing,
                brewing,
                shield_runtime_id: catalog.creative.shield_runtime_id,
            }),
        })
    }

    #[must_use]
    pub fn get(&self, id: u32) -> Option<&KnownRecipe> {
        self.recipes.get(usize::try_from(id.checked_sub(1)?).ok()?)
    }

    pub fn iter(&self) -> impl Iterator<Item = (u32, &KnownRecipe)> {
        (1..).zip(&self.recipes)
    }

    #[must_use]
    pub fn packet(&self) -> &Arc<CraftingData> {
        &self.packet
    }
}

fn brewing_recipe(recipe: &KnownRecipe) -> Option<BrewingRecipe> {
    let [
        Some(KnownIngredient::Item { network_id, data }),
        Some(KnownIngredient::Item {
            network_id: reagent,
            ..
        }),
    ] = recipe.ingredients.as_slice()
    else {
        return None;
    };
    let result = recipe.results.first()?;
    Some(BrewingRecipe {
        input: *network_id,
        input_data: data.map(u32::cast_signed),
        reagent: *reagent,
        output: result.network_id,
        output_data: result.metadata.cast_signed(),
    })
}

struct Described {
    name: String,
    station: Station,
    shape: Option<RecipeShape>,
    ingredients: Vec<Option<Ingredient>>,
    results: Vec<Product>,
    priority: i32,
}

impl From<Recipe> for Described {
    fn from(recipe: Recipe) -> Self {
        match recipe {
            Recipe::Shaped {
                name,
                width,
                height,
                is_mirrored,
                ingredients,
                results,
                priority,
            } => Self {
                name,
                station: Station::CraftingTable,
                shape: Some(RecipeShape {
                    width,
                    height,
                    is_mirrored,
                }),
                ingredients,
                results,
                priority,
            },
            Recipe::Shapeless {
                name,
                ingredients,
                results,
                priority,
            } => Self {
                name,
                station: Station::CraftingTable,
                shape: None,
                ingredients: ingredients.into_iter().map(Some).collect(),
                results,
                priority,
            },
            Recipe::Stonecutting {
                name,
                ingredient,
                result,
                priority,
            } => Self {
                name,
                station: Station::Stonecutter,
                shape: None,
                ingredients: vec![Some(ingredient)],
                results: vec![result],
                priority,
            },
            Recipe::Smelting {
                name,
                station,
                ingredient,
                result,
            } => Self {
                name,
                station,
                shape: None,
                ingredients: vec![Some(ingredient)],
                results: vec![result],
                priority: 0,
            },
            Recipe::Brewing {
                name,
                input,
                reagent,
                result,
            } => Self {
                name,
                station: Station::BrewingStand,
                shape: None,
                ingredients: vec![Some(input), Some(reagent)],
                results: vec![result],
                priority: 0,
            },
            Recipe::Smithing {
                name,
                base,
                addition,
                template,
                result,
            } => Self {
                name,
                station: Station::SmithingTable,
                shape: None,
                ingredients: vec![Some(base), Some(addition), Some(template)],
                results: result.into_iter().collect(),
                priority: 0,
            },
        }
    }
}

impl Described {
    fn known_in(&self, catalog: &SpawnCatalog) -> Result<KnownRecipe, String> {
        let slots = self.ingredients.len();
        let is_laid_out = self.shape.is_none_or(|shape| {
            let sides = [shape.width, shape.height];
            sides.iter().all(|side| (1..=GRID_SIDE).contains(side))
                && usize::from(shape.width) * usize::from(shape.height) == slots
        });
        if !is_laid_out || slots > GRID_SLOTS || self.ingredients.iter().all(Option::is_none) {
            return Err("has no valid shape".to_owned());
        }
        let is_trim = self.station == Station::SmithingTable && self.results.is_empty();
        if !is_trim && !(1..=MAX_RESULTS).contains(&self.results.len()) {
            return Err(format!("must have between 1 and {MAX_RESULTS} results"));
        }
        let ingredients = self.ingredients.iter().map(|ingredient| {
            let ingredient = ingredient.as_ref();
            ingredient
                .map(|ingredient| known_ingredient(ingredient, catalog))
                .transpose()
        });
        let results = self.results.iter().map(|product| {
            if product.count == 0 {
                return Err(format!("makes no {}", product.name));
            }
            let stack = item_with_data(&product.name, product.data, catalog);
            let stack = stack.ok_or_else(|| unknown(&product.name))?;
            Ok(ItemStack {
                count: product.count.into(),
                nbt: product.nbt.clone().map(Arc::new).or(stack.nbt),
                ..stack
            })
        });
        Ok(KnownRecipe {
            station: self.station,
            shape: self.shape,
            ingredients: ingredients.collect::<Result<_, String>>()?,
            results: results.collect::<Result<_, String>>()?,
        })
    }
}

fn known_ingredient(
    ingredient: &Ingredient,
    catalog: &SpawnCatalog,
) -> Result<KnownIngredient, String> {
    match ingredient {
        Ingredient::Item { name, data } => {
            let mut items = catalog.items.iter();
            let item = items.find(|item| item.name == *name);
            Ok(KnownIngredient::Item {
                network_id: item.ok_or_else(|| unknown(name))?.runtime_id.into(),
                data: data
                    .map(u32::try_from)
                    .transpose()
                    .map_err(|_| format!("uses {name} with a negative number"))?,
            })
        }
        Ingredient::Tag(tag) => Ok(KnownIngredient::Tag(tag.clone())),
    }
}

fn unknown(name: &str) -> String {
    format!("uses {name}, which does not exist")
}

fn shown_ingredient(ingredient: &Option<Ingredient>) -> RecipeIngredient {
    match ingredient {
        None => RecipeIngredient::Empty,
        Some(Ingredient::Item { name, data }) => RecipeIngredient::Item {
            name: name.clone(),
            metadata: *data,
        },
        Some(Ingredient::Tag(tag)) => RecipeIngredient::Tag(tag.clone()),
    }
}
