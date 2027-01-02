#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

pub mod anvils;
pub mod beds;
mod bone_meal;
pub mod brewing;
pub mod combat;
mod copper;
pub mod crafting;
pub mod enchanting;
pub mod experience;
pub mod fire;
pub mod fishing;
pub mod frames;
pub mod furnaces;
pub mod gravity;
pub mod hazards;
pub mod hunger;
mod leaves;
mod light;
pub mod liquids;
pub mod meals;
pub mod paintings;
pub mod plants;
mod potions;
pub mod projectiles;
mod trees;

use meow_player::{Feature, Module, Modules, Setup, SetupError};

pub fn with_features(
    modules: Modules,
    setup: &mut Setup,
    is_wanted: impl Fn(Feature) -> bool,
) -> Result<Modules, SetupError> {
    with_appetite(modules, setup, is_wanted, hunger::module)
}

pub fn with_appetite(
    modules: Modules,
    setup: &mut Setup,
    is_wanted: impl Fn(Feature) -> bool,
    appetite: fn() -> hunger::Appetite,
) -> Result<Modules, SetupError> {
    let mut before = Modules::default();
    let mut after = Modules::default();
    for feature in Feature::ALL {
        if !is_wanted(feature) || setup.is_off(feature) {
            continue;
        }
        after = match feature {
            Feature::Combat => {
                before = unless_brought(before, &modules, combat::module);
                after
            }
            Feature::Projectiles => {
                let has_experience =
                    is_wanted(Feature::Experience) && !setup.is_off(Feature::Experience);
                let create = if has_experience {
                    projectiles::module
                } else {
                    projectiles::without_experience
                };
                let after = unless_brought(after, &modules, create);
                let fishing = if has_experience {
                    fishing::module
                } else {
                    fishing::without_experience
                };
                unless_brought(after, &modules, fishing)
            }
            Feature::Hunger => unless_brought(after, &modules, appetite),
            Feature::Hazards => unless_brought(after, &modules, hazards::module),
            Feature::Meals => unless_brought(after, &modules, meals::module),
            Feature::Experience => unless_brought(after, &modules, experience::module),
            Feature::Crafting => unless_brought(after, &modules, crafting::module),
            Feature::Furnaces => unless_brought(after, &modules, furnaces::module),
            Feature::Enchanting => unless_brought(after, &modules, enchanting::module),
            Feature::Anvils => unless_brought(after, &modules, anvils::module),
            Feature::Liquids => unless_brought(after, &modules, liquids::module),
            Feature::Gravity => unless_brought(after, &modules, gravity::module),
            Feature::Plants => unless_brought(after, &modules, plants::module),
            Feature::Beds => unless_brought(after, &modules, beds::module),
            Feature::Frames => unless_brought(after, &modules, frames::module),
            Feature::Paintings => unless_brought(after, &modules, paintings::module),
            Feature::Fire => unless_brought(after, &modules, fire::module),
            Feature::Brewing => unless_brought(after, &modules, brewing::module),
        };
    }
    before.prepare_in(setup)?;
    after.prepare_in(setup)?;
    Ok(before.followed_by(modules).followed_by(after))
}

fn unless_brought<M: Module>(chosen: Modules, brought: &Modules, create: fn() -> M) -> Modules {
    if brought.contains::<M>() {
        chosen
    } else {
        chosen.with(create)
    }
}
