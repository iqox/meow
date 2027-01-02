use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use meow_player::{
    Control, Craft, Crafted, Ingredient, KnownIngredient, KnownRecipe, Module, PlayerView, Product,
    Recipe, RecipeBook, Setup, SetupError, Station,
};
use meow_protocol::{ItemStack, TRIM_MATERIALS, TRIM_PATTERNS, TRIM_TEMPLATE};

const RECIPES: &str = include_str!("../data/recipes.txt");
const STONECUTTING: &str = include_str!("../data/stonecutting.txt");
const TAGS: &str = include_str!("../data/tags.txt");
const SMALL_GRID: usize = 4;
const UPGRADE_TEMPLATE: &str = "minecraft:netherite_upgrade_smithing_template";
const UPGRADE_MATERIAL: &str = "minecraft:netherite_ingot";
const UPGRADED: [&str; 12] = [
    "axe",
    "boots",
    "chestplate",
    "helmet",
    "hoe",
    "horse_armor",
    "leggings",
    "nautilus_armor",
    "pickaxe",
    "shovel",
    "spear",
    "sword",
];
const SMALL_GRID_SIDE: usize = 2;
const LARGE_GRID_SIDE: usize = 3;

#[derive(Debug, Default)]
pub struct Crafting {
    recipes: Arc<RecipeBook>,
    tags: BTreeMap<String, BTreeSet<i32>>,
    trims: BTreeMap<i32, &'static str>,
}

#[must_use]
pub fn module() -> Crafting {
    Crafting::default()
}

impl Module for Crafting {
    type Player = ();

    fn prepare(setup: &mut Setup) -> Result<(), SetupError> {
        let recipes = RECIPES.lines().map(|line| {
            read_recipe(line).ok_or_else(|| format!("this recipe cannot be read: {line}").into())
        });
        setup.recipes(recipes.collect::<Result<Vec<Recipe>, SetupError>>()?);
        setup.recipes(UPGRADED.map(upgrade).into());
        setup.recipes(vec![trim()]);
        let recipes = STONECUTTING.lines().map(|line| {
            read_stonecutting(line)
                .ok_or_else(|| format!("this recipe cannot be read: {line}").into())
        });
        setup.recipes(recipes.collect::<Result<Vec<_>, SetupError>>()?);
        Ok(())
    }

    fn started(&mut self, level: &mut Control<'_, Self>) {
        self.recipes = Arc::clone(level.recipes());
        for line in TAGS.lines() {
            let mut words = line.split(' ').map(full_name);
            let Some(tag) = words.next() else {
                continue;
            };
            let items = words.filter_map(|name| level.item(&name, 1));
            let items = items.map(|item| item.network_id).collect();
            self.tags.insert(tag, items);
        }
        let patterns = TRIM_PATTERNS.map(|name| (format!("minecraft:{name}{TRIM_TEMPLATE}"), name));
        let materials = TRIM_MATERIALS.map(|material| (material.item.to_owned(), material.name));
        for (item, name) in patterns.into_iter().chain(materials) {
            let item = level.item(&item, 1);
            self.trims.extend(item.map(|item| (item.network_id, name)));
        }
        level.open_stations(&[
            Station::Inventory,
            Station::CraftingTable,
            Station::SmithingTable,
            Station::Stonecutter,
        ]);
    }

    fn may_craft(
        &mut self,
        _player: &mut PlayerView<'_, ()>,
        station: Station,
        craft: &Craft,
        inputs: &[ItemStack],
    ) -> Option<Crafted> {
        let (id, times) = match *craft {
            Craft::Recipe { id, times } | Craft::Auto { id, times } => (id, times),
            _ => return None,
        };
        let recipe = self.recipes.get(id)?;
        if station == Station::SmithingTable {
            return (times == 1).then(|| self.smith(recipe, inputs))?;
        }
        if station == Station::Stonecutter && !matches!(craft, Craft::Recipe { .. }) {
            return None;
        }
        let consumed = match craft {
            Craft::Recipe { .. } => self.spent_in_grid(recipe, times, inputs)?,
            _ => self.spent_from_book(recipe, times, inputs)?,
        };
        let results = recipe.results.iter().map(|result| ItemStack {
            count: result.count * u16::from(times),
            ..result.clone()
        });
        Some(Crafted {
            consumed,
            results: results.collect(),
            levels: 0,
        })
    }
}

impl Crafting {
    fn smith(&self, recipe: &KnownRecipe, inputs: &[ItemStack]) -> Option<Crafted> {
        let [base, addition, template] = inputs else {
            return None;
        };
        let is_met = recipe.ingredients.len() == inputs.len()
            && recipe.ingredients.iter().zip(inputs).all(|(wanted, laid)| {
                laid.count > 0
                    && wanted
                        .as_ref()
                        .is_some_and(|wanted| self.is_met(wanted, laid))
            });
        let base = ItemStack {
            count: 1,
            ..base.clone()
        };
        let result = match recipe.results.first() {
            Some(result) => ItemStack {
                network_id: result.network_id,
                ..base
            },
            None => {
                let pattern = self.trims.get(&template.network_id)?;
                let material = self.trims.get(&addition.network_id)?;
                let trimmed = base.clone().trimmed(pattern, material);
                (trimmed != base).then_some(trimmed)?
            }
        };
        is_met.then(|| Crafted {
            consumed: (0..inputs.len()).map(|cell| (cell, 1)).collect(),
            results: vec![result],
            levels: 0,
        })
    }

    fn is_met(&self, ingredient: &KnownIngredient, stack: &ItemStack) -> bool {
        match ingredient {
            KnownIngredient::Item { network_id, data } => {
                *network_id == stack.network_id && data.is_none_or(|data| data == stack.metadata)
            }
            KnownIngredient::Tag(tag) => self
                .tags
                .get(tag)
                .is_some_and(|items| items.contains(&stack.network_id)),
        }
    }

    fn spent_in_grid(
        &self,
        recipe: &KnownRecipe,
        times: u8,
        inputs: &[ItemStack],
    ) -> Option<Vec<(usize, u8)>> {
        let filled = inputs
            .iter()
            .enumerate()
            .filter(|(_, input)| input.count > 0);
        let spent: Vec<(usize, u8)> = filled.map(|(cell, _)| (cell, times)).collect();
        let is_enough = spent
            .iter()
            .all(|(cell, _)| inputs[*cell].count >= u16::from(times));
        let is_met = match recipe.shape {
            Some(shape) => {
                let [width, height] = [shape.width, shape.height].map(usize::from);
                self.is_laid_out(recipe, [width, height], false, inputs)
                    || (shape.is_mirrored
                        && self.is_laid_out(recipe, [width, height], true, inputs))
            }
            None => {
                let stacks = spent.iter().map(|(cell, _)| (&inputs[*cell], times.into()));
                self.can_share_out(recipe, times, stacks.collect())
            }
        };
        (is_enough && is_met).then_some(spent)
    }

    fn is_laid_out(
        &self,
        recipe: &KnownRecipe,
        [width, height]: [usize; 2],
        is_mirrored: bool,
        inputs: &[ItemStack],
    ) -> bool {
        let side = match inputs.len() {
            SMALL_GRID => SMALL_GRID_SIDE,
            _ => LARGE_GRID_SIDE,
        };
        if width > side || height > side {
            return false;
        }
        let wanted = |column: usize, row: usize| {
            let column = match is_mirrored {
                true => width.checked_sub(column + 1)?,
                false => column,
            };
            let is_inside = column < width && row < height;
            is_inside.then(|| recipe.ingredients[row * width + column].as_ref())?
        };
        let starts =
            (0..=side - height).flat_map(|top| (0..=side - width).map(move |left| [left, top]));
        starts.into_iter().any(|[left, top]| {
            inputs.iter().enumerate().all(|(cell, input)| {
                let column = (cell % side).checked_sub(left);
                let row = (cell / side).checked_sub(top);
                let ingredient = column.zip(row);
                match ingredient.and_then(|(column, row)| wanted(column, row)) {
                    Some(ingredient) => input.count > 0 && self.is_met(ingredient, input),
                    None => input.count == 0,
                }
            })
        })
    }

    fn spent_from_book(
        &self,
        recipe: &KnownRecipe,
        times: u8,
        inputs: &[ItemStack],
    ) -> Option<Vec<(usize, u8)>> {
        let spent = inputs.iter().enumerate();
        let spent = spent.map(|(index, input)| Some((index, u8::try_from(input.count).ok()?)));
        let stacks = inputs.iter().map(|input| (input, input.count.into()));
        self.can_share_out(recipe, times, stacks.collect())
            .then(|| spent.collect())?
    }

    fn can_share_out(
        &self,
        recipe: &KnownRecipe,
        times: u8,
        stacks: Vec<(&ItemStack, u32)>,
    ) -> bool {
        let ingredients: Vec<&KnownIngredient> = recipe.ingredients.iter().flatten().collect();
        let offered = stacks
            .iter()
            .map(|(_, count)| u64::from(*count))
            .sum::<u64>();
        if offered != ingredients.len() as u64 * u64::from(times) {
            return false;
        }
        let accepts = ingredients.iter().map(|ingredient| {
            let stacks = stacks.iter();
            stacks
                .map(|(stack, _)| self.is_met(ingredient, stack))
                .collect()
        });
        let mut sharing = Sharing {
            accepts: accepts.collect(),
            given: vec![vec![0; stacks.len()]; ingredients.len()],
            left: stacks.iter().map(|(_, count)| *count).collect(),
        };
        (0..ingredients.len()).all(|ingredient| {
            let mut missing = u32::from(times);
            while missing > 0 {
                let mut seen = vec![false; stacks.len()];
                match sharing.give(ingredient, missing, &mut seen) {
                    0 => return false,
                    given => missing -= given,
                }
            }
            true
        })
    }
}

struct Sharing {
    accepts: Vec<Vec<bool>>,
    given: Vec<Vec<u32>>,
    left: Vec<u32>,
}

impl Sharing {
    fn give(&mut self, ingredient: usize, wanted: u32, seen: &mut [bool]) -> u32 {
        for stack in 0..self.left.len() {
            if seen[stack] || !self.accepts[ingredient][stack] {
                continue;
            }
            seen[stack] = true;
            if self.left[stack] == 0 {
                for other in 0..self.given.len() {
                    let held = self.given[other][stack];
                    if other == ingredient || held == 0 {
                        continue;
                    }
                    let freed = self.give(other, wanted.min(held), seen);
                    if freed > 0 {
                        self.given[other][stack] -= freed;
                        self.left[stack] += freed;
                        break;
                    }
                }
            }
            let given = wanted.min(self.left[stack]);
            if given > 0 {
                self.left[stack] -= given;
                self.given[ingredient][stack] += given;
                return given;
            }
        }
        0
    }
}

pub(crate) fn items_tagged(tag: &str) -> impl Iterator<Item = &'static str> {
    let mut lines = TAGS.lines().map(|line| line.split(' '));
    let line = lines.find_map(|mut words| (words.next() == Some(tag)).then_some(words));
    line.into_iter().flatten()
}

fn upgrade(piece: &str) -> Recipe {
    let item = |name: String| Ingredient::Item { name, data: None };
    let name = format!("minecraft:netherite_{piece}");
    Recipe::Smithing {
        name: format!("smithing_netherite_{piece}"),
        base: item(format!("minecraft:diamond_{piece}")),
        addition: item(UPGRADE_MATERIAL.to_owned()),
        template: item(UPGRADE_TEMPLATE.to_owned()),
        result: Some(Product::new(name, 1)),
    }
}

fn trim() -> Recipe {
    let tag = |name: &str| Ingredient::Tag(format!("minecraft:{name}"));
    Recipe::Smithing {
        name: "minecraft:smithing_armor_trim".to_owned(),
        base: tag("trimmable_armors"),
        addition: tag("trim_materials"),
        template: tag("trim_templates"),
        result: None,
    }
}

fn read_stonecutting(line: &str) -> Option<Recipe> {
    let (needed, made) = line.split_once(" > ")?;
    let mut words = needed.split(' ');
    Some(Recipe::Stonecutting {
        name: format!("stonecutting_{}", words.next()?),
        priority: words.next()?.parse().ok()?,
        ingredient: read_ingredient(words.next()?)??,
        result: read_product(made)?,
    })
}

fn read_recipe(line: &str) -> Option<Recipe> {
    let (needed, made) = line.split_once(" > ")?;
    let mut words = needed.split(' ');
    let name = words.next()?.to_owned();
    let priority = words.next()?.parse().ok()?;
    let shape = words.next()?;
    let ingredients: Vec<Option<Ingredient>> = words.map(read_ingredient).collect::<Option<_>>()?;
    let results = made.split(' ').map(read_product).collect::<Option<_>>()?;
    let Some((width, height)) = shape.split_once('x') else {
        return Some(Recipe::Shapeless {
            name,
            ingredients: ingredients.into_iter().collect::<Option<_>>()?,
            results,
            priority,
        });
    };
    Some(Recipe::Shaped {
        name,
        width: width.parse().ok()?,
        height: height.parse().ok()?,
        is_mirrored: true,
        ingredients,
        results,
        priority,
    })
}

fn read_ingredient(word: &str) -> Option<Option<Ingredient>> {
    if word == "-" {
        return Some(None);
    }
    if let Some(tag) = word.strip_prefix('#') {
        return Some(Some(Ingredient::Tag(full_name(tag))));
    }
    let (name, data) = match word.split_once('=') {
        Some((name, data)) => (name, Some(data.parse().ok()?)),
        None => (word, None),
    };
    Some(Some(Ingredient::Item {
        name: full_name(name),
        data,
    }))
}

fn read_product(word: &str) -> Option<Product> {
    let (word, nbt) = word
        .split_once('@')
        .map_or((word, None), |(word, nbt)| (word, Some(nbt)));
    let (item, count) = word.split_once('*')?;
    let (name, data) = item.split_once('=').unwrap_or((item, "0"));
    let product = Product {
        data: data.parse().ok()?,
        ..Product::new(full_name(name), count.parse().ok()?)
    };
    let Some(nbt) = nbt else {
        return Some(product);
    };
    let (pairs, rest) = nbt.as_bytes().as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    let bytes = pairs
        .iter()
        .map(|[high, low]| {
            let high = char::from(*high).to_digit(16)?;
            let low = char::from(*low).to_digit(16)?;
            u8::try_from(high * 16 + low).ok()
        })
        .collect::<Option<Vec<_>>>()?;
    product.with_network_nbt(&bytes)
}

fn full_name(name: &str) -> String {
    format!("minecraft:{name}")
}
