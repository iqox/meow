use std::collections::BTreeMap;

use meow_player::{
    BREW_TICKS, BrewingStand, Control, Ingredient, KnownIngredient, Module, Product, Recipe, Setup,
    SetupError, Sound, Station,
};
use meow_protocol::ItemStack;

const BREWING: &str = include_str!("../data/brewing.txt");
const BOTTLES: [&str; 3] = ["potion", "splash_potion", "lingering_potion"];
const BOTTLE_CHANGES: [[&str; 3]; 2] = [
    ["potion", "gunpowder", "splash_potion"],
    ["splash_potion", "dragon_breath", "lingering_potion"],
];
const BREWS_PER_POWDER: u16 = 20;
const BREWED_SOUND: &str = "random.potion.brewed";

#[derive(Debug)]
struct Mix {
    data: Option<u32>,
    result: ItemStack,
}

#[derive(Debug, Default)]
pub struct Brewing {
    mixes: BTreeMap<(i32, i32), Vec<Mix>>,
    powder: Option<i32>,
}

#[must_use]
pub fn module() -> Brewing {
    Brewing::default()
}

impl Module for Brewing {
    type Player = ();

    fn prepare(setup: &mut Setup) -> Result<(), SetupError> {
        let mut recipes = Vec::new();
        for line in BREWING.lines() {
            let mix = read_mix(line).ok_or_else(|| format!("this mix cannot be read: {line}"))?;
            let (data, reagent, made) = mix;
            recipes.extend(BOTTLES.map(|bottle| recipe(bottle, Some(data), reagent, bottle, made)));
        }
        let changes = BOTTLE_CHANGES.into_iter();
        recipes.extend(changes.map(|[input, reagent, made]| recipe(input, None, reagent, made, 0)));
        setup.recipes(recipes);
        Ok(())
    }

    fn started(&mut self, level: &mut Control<'_, Self>) {
        for (_, recipe) in level.recipes().iter() {
            if recipe.station == Station::BrewingStand
                && let [
                    Some(KnownIngredient::Item { network_id, data }),
                    Some(KnownIngredient::Item {
                        network_id: reagent,
                        ..
                    }),
                ] = recipe.ingredients.as_slice()
                && let [result] = recipe.results.as_slice()
            {
                let known = self.mixes.entry((*network_id, *reagent)).or_default();
                known.push(Mix {
                    data: *data,
                    result: result.clone(),
                });
            }
        }
        self.powder = level.item("blaze_powder", 1).map(|item| item.network_id);
        level.open_stations(&[Station::BrewingStand]);
    }

    fn settled(&mut self, level: &mut Control<'_, Self>, changed: &[[i32; 3]]) {
        for position in changed {
            if level.brewing_stand(*position).is_some() {
                level.schedule(*position, 1);
            }
        }
    }

    fn due(&mut self, level: &mut Control<'_, Self>, position: [i32; 3]) {
        let Some(mut stand) = level.brewing_stand(position) else {
            return;
        };
        let is_done = self.finish(&mut stand);
        self.begin(&mut stand);
        if !level.set_brewing_stand(position, &stand) {
            return;
        }
        if is_done {
            let centre = position.map(block_centre);
            level.play_sound(&Sound::new(BREWED_SOUND), centre);
        }
        if stand.brewed > 0 {
            level.schedule(position, u32::from(BREW_TICKS - stand.brewed).max(1));
        }
    }
}

impl Brewing {
    fn finish(&self, stand: &mut BrewingStand) -> bool {
        if stand.brewed < BREW_TICKS {
            return false;
        }
        stand.brewed = 0;
        let made = self.mixed(stand);
        let is_done = made.iter().any(Option::is_some);
        for (bottle, made) in stand.bottles.iter_mut().zip(made) {
            if made.is_some() {
                *bottle = made;
            }
        }
        if is_done {
            stand.reagent = stand.reagent.take().and_then(without_one);
        }
        is_done
    }

    fn begin(&self, stand: &mut BrewingStand) {
        let is_powder = |fuel: &ItemStack| Some(fuel.network_id) == self.powder;
        if stand.brews_left == 0 && stand.fuel.as_ref().is_some_and(is_powder) {
            stand.fuel = stand.fuel.take().and_then(without_one);
            stand.brews_left = BREWS_PER_POWDER;
            stand.brews_total = BREWS_PER_POWDER;
        }
        if self.mixed(stand).iter().all(Option::is_none) {
            stand.brewed = 0;
        } else if stand.brewed == 0 && stand.brews_left > 0 {
            stand.brews_left -= 1;
            stand.brewed = 1;
        }
    }

    fn mixed(&self, stand: &BrewingStand) -> [Option<ItemStack>; 3] {
        stand.bottles.each_ref().map(|bottle| {
            let (bottle, reagent) = (bottle.as_ref()?, stand.reagent.as_ref()?);
            let mixes = self.mixes.get(&(bottle.network_id, reagent.network_id))?;
            let is_same = |mix: &&Mix| mix.data.is_none_or(|data| data == bottle.metadata);
            let mix = mixes.iter().find(is_same)?;
            Some(ItemStack {
                network_id: mix.result.network_id,
                metadata: match mix.data {
                    Some(_) => mix.result.metadata,
                    None => bottle.metadata,
                },
                ..bottle.clone()
            })
        })
    }
}

#[allow(clippy::cast_precision_loss)]
fn block_centre(axis: i32) -> f32 {
    axis as f32 + 0.5
}

fn without_one(stack: ItemStack) -> Option<ItemStack> {
    let count = stack.count.checked_sub(1).filter(|count| *count > 0)?;
    Some(ItemStack { count, ..stack })
}

fn read_mix(line: &str) -> Option<(i16, &str, i16)> {
    let mut words = line.split(' ');
    let data = words.next()?.parse().ok()?;
    let reagent = words.next()?;
    Some((data, reagent, words.next()?.parse().ok()?))
}

fn recipe(bottle: &str, data: Option<i16>, reagent: &str, made: &str, made_data: i16) -> Recipe {
    let item = |name: &str, data| Ingredient::Item {
        name: format!("minecraft:{name}"),
        data,
    };
    Recipe::Brewing {
        name: format!("{bottle} with {reagent}"),
        input: item(bottle, data),
        reagent: item(reagent, None),
        result: Product {
            data: made_data,
            ..Product::new(format!("minecraft:{made}"), 1)
        },
    }
}
