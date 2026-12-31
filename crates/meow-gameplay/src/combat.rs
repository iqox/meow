use meow_player::{
    Cause, Combat, Control, Damage, HARM_PER_BLOCK, Level, Module, PlayerId, seconds,
};
use meow_protocol::Enchantment;

const GENTLE_FALL: f32 = 4.0;
const FIRE_PER_LEVEL: u64 = seconds(4);
const THORNS_PER_LEVEL: f64 = 0.15;
const MOST_THORNS: f64 = 4.0;
const THORNS: Cause = Cause::Other("thorns");

#[derive(Debug, Default)]
pub struct Fighting;

#[must_use]
pub fn module() -> Fighting {
    Fighting
}

impl Module for Fighting {
    type Player = ();

    fn started(&mut self, level: &mut Control<'_, Self>) {
        level.set_combat(Combat::default().falls(GENTLE_FALL, HARM_PER_BLOCK));
    }

    fn hurt(&mut self, level: &mut Control<'_, Self>, id: PlayerId, damage: &Damage) {
        let Cause::Attack(attacker) = damage.cause else {
            return;
        };
        let weapon = damage.weapon.as_ref();
        let fire = weapon.map_or(0, |item| item.enchantment_level(Enchantment::FireAspect));
        if fire > 0
            && let Some(mut player) = level.player(id)
        {
            player.ignite(FIRE_PER_LEVEL * u64::from(fire));
        }
        let pricks = prick(level, id);
        if pricks > 0.0
            && let Some(mut player) = level.player(attacker)
        {
            player.hurt(pricks, THORNS);
        }
    }
}

#[allow(clippy::cast_possible_truncation)]
fn prick(level: &mut Control<'_, Fighting>, id: PlayerId) -> f32 {
    let session = Level::player(level, id);
    let thorns = session.map_or([0; 4], |session| {
        let armour = session.inventory().armour();
        armour.map(|piece| piece.stack.enchantment_level(Enchantment::Thorns))
    });
    let mut pricks = 0.0;
    for piece in thorns.into_iter().filter(|piece| *piece > 0) {
        if level.roll() < f64::from(piece) * THORNS_PER_LEVEL {
            pricks += (level.roll() * MOST_THORNS).floor() as f32 + 1.0;
        }
    }
    pricks
}
