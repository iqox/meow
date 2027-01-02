use meow_binary::Writer;

use crate::error::ProtocolError;
use crate::item::{ItemStack, write_item_stack, write_len};

const ANY_METADATA: i32 = 32_767;
const DESCRIPTOR_EMPTY: u32 = 0;
const DESCRIPTOR_NAMED: u32 = 1;
const DESCRIPTOR_ITEM: &str = "name";
const DESCRIPTOR_TAG: &str = "item_tag";
const UNLOCK_ALWAYS: i32 = 1;
const UNUSED_LISTS_BEFORE_SMITHING: usize = 4;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RecipeIngredient {
    Empty,
    Item { name: String, metadata: Option<i16> },
    Tag(String),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RecipeShape {
    pub width: u8,
    pub height: u8,
    pub is_mirrored: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CraftingRecipe {
    pub network_id: u32,
    pub name: String,
    pub shape: Option<RecipeShape>,
    pub ingredients: Vec<RecipeIngredient>,
    pub results: Vec<ItemStack>,
    pub block: String,
    pub priority: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SmithingRecipe {
    pub network_id: u32,
    pub name: String,
    pub template: RecipeIngredient,
    pub base: RecipeIngredient,
    pub addition: RecipeIngredient,
    pub result: Option<ItemStack>,
    pub block: String,
}

impl SmithingRecipe {
    #[must_use]
    pub const fn is_trim(&self) -> bool {
        self.result.is_none()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BrewingRecipe {
    pub input: i32,
    pub input_data: Option<i32>,
    pub reagent: i32,
    pub output: i32,
    pub output_data: i32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CraftingData {
    pub recipes: Vec<CraftingRecipe>,
    pub smithing: Vec<SmithingRecipe>,
    pub brewing: Vec<BrewingRecipe>,
    pub shield_runtime_id: i32,
}

pub(crate) fn write_crafting_data(
    writer: &mut Writer<'_>,
    data: &CraftingData,
) -> Result<(), ProtocolError> {
    let recipes = data.recipes.iter();
    let (shaped, shapeless): (Vec<_>, Vec<_>) = recipes.partition(|recipe| recipe.shape.is_some());
    for recipes in [shaped, shapeless] {
        write_len(writer, recipes.len())?;
        for recipe in recipes {
            write_recipe(writer, recipe, data.shield_runtime_id)?;
        }
    }
    for _ in 0..UNUSED_LISTS_BEFORE_SMITHING {
        writer.write_var_u32(0);
    }
    let smithing = data.smithing.iter();
    let (trims, upgrades): (Vec<_>, Vec<_>) = smithing.partition(|recipe| recipe.is_trim());
    for recipes in [upgrades, trims] {
        write_len(writer, recipes.len())?;
        for recipe in recipes {
            write_smithing_recipe(writer, recipe, data.shield_runtime_id)?;
        }
    }
    let brewing = data.brewing.iter();
    let (potions, bottles): (Vec<&BrewingRecipe>, Vec<&BrewingRecipe>) =
        brewing.partition(|recipe| recipe.input_data.is_some());
    write_len(writer, potions.len())?;
    for recipe in potions {
        writer.write_var_i32(recipe.input);
        writer.write_var_i32(recipe.input_data.unwrap_or(0));
        writer.write_var_i32(recipe.reagent);
        writer.write_var_i32(0);
        writer.write_var_i32(recipe.output);
        writer.write_var_i32(recipe.output_data);
    }
    write_len(writer, bottles.len())?;
    for recipe in bottles {
        writer.write_var_i32(recipe.input);
        writer.write_var_i32(recipe.reagent);
        writer.write_var_i32(recipe.output);
    }
    writer.write_var_u32(0);
    writer.write_bool(true);
    Ok(())
}

fn write_smithing_recipe(
    writer: &mut Writer<'_>,
    recipe: &SmithingRecipe,
    shield_runtime_id: i32,
) -> Result<(), ProtocolError> {
    writer.write_str(&recipe.name)?;
    for ingredient in [&recipe.template, &recipe.base, &recipe.addition] {
        write_ingredient(writer, ingredient)?;
    }
    if let Some(result) = &recipe.result {
        write_item_stack(writer, result, shield_runtime_id)?;
    }
    writer.write_str(&recipe.block)?;
    writer.write_var_u32(recipe.network_id);
    Ok(())
}

fn write_recipe(
    writer: &mut Writer<'_>,
    recipe: &CraftingRecipe,
    shield_runtime_id: i32,
) -> Result<(), ProtocolError> {
    writer.write_str(&recipe.name)?;
    if let Some(shape) = recipe.shape {
        writer.write_var_i32(shape.width.into());
        writer.write_var_i32(shape.height.into());
    }
    write_len(writer, recipe.ingredients.len())?;
    for ingredient in &recipe.ingredients {
        write_ingredient(writer, ingredient)?;
    }
    write_len(writer, recipe.results.len())?;
    for result in &recipe.results {
        write_item_stack(writer, result, shield_runtime_id)?;
    }
    writer.write_i64_le(0);
    writer.write_i64_le(0);
    writer.write_str(&recipe.block)?;
    writer.write_var_i32(recipe.priority);
    if let Some(shape) = recipe.shape {
        writer.write_bool(shape.is_mirrored);
    }
    writer.write_bool(true);
    writer.write_var_i32(UNLOCK_ALWAYS);
    writer.write_bool(false);
    writer.write_var_u32(recipe.network_id);
    Ok(())
}

fn write_ingredient(
    writer: &mut Writer<'_>,
    ingredient: &RecipeIngredient,
) -> Result<(), ProtocolError> {
    let metadata = match ingredient {
        RecipeIngredient::Empty => {
            writer.write_var_u32(DESCRIPTOR_EMPTY);
            None
        }
        RecipeIngredient::Item { name, metadata } => {
            writer.write_var_u32(DESCRIPTOR_NAMED);
            writer.write_str(DESCRIPTOR_ITEM)?;
            writer.write_str(name)?;
            *metadata
        }
        RecipeIngredient::Tag(tag) => {
            writer.write_var_u32(DESCRIPTOR_NAMED);
            writer.write_str(DESCRIPTOR_TAG)?;
            writer.write_str(tag)?;
            None
        }
    };
    writer.write_var_i32(metadata.map_or(ANY_METADATA, i32::from));
    writer.write_var_i32(i32::from(*ingredient != RecipeIngredient::Empty));
    Ok(())
}
