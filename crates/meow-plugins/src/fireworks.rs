use meow_contract::{BurstData, BurstShape as ContractShape, Dye as ContractDye, FireworkData};
use meow_player::{
    Burst, BurstShape, Control, Dye, Firework, MAX_BURST_COLOURS, MAX_FIREWORK_BURSTS,
    MAX_FIREWORK_FLIGHT,
};

use crate::check::{Ledger, is_valid_world_pos};
use crate::shelf::Shelf;

pub(crate) const MAX_FIREWORKS: u32 = 16;

pub(crate) fn launch(
    level: &mut Control<'_, Shelf>,
    ledger: &mut Ledger,
    plugin: &str,
    data: FireworkData,
) {
    if !is_valid_world_pos(data.position)
        || !(1..=MAX_FIREWORK_FLIGHT).contains(&data.flight)
        || data.bursts.len() > MAX_FIREWORK_BURSTS
        || data.bursts.iter().any(|burst| {
            burst.colours.len() > MAX_BURST_COLOURS || burst.fades.len() > MAX_BURST_COLOURS
        })
    {
        return;
    }
    let Some(left) = ledger.fireworks_left.checked_sub(1) else {
        ledger
            .unknowns
            .note_limit(plugin, "fireworks", MAX_FIREWORKS);
        return;
    };
    ledger.fireworks_left = left;
    let mut firework = Firework::new().flying_for(data.flight);
    for burst in data.bursts {
        firework = firework.burst(build_burst(burst));
    }
    level.launch_firework(firework, data.position);
}

fn build_burst(data: BurstData) -> Burst {
    let colours: Vec<Dye> = data.colours.into_iter().map(dye).collect();
    let fades: Vec<Dye> = data.fades.into_iter().map(dye).collect();
    let mut burst = Burst::new(burst_shape(data.shape), &colours).fading_to(&fades);
    if data.twinkles {
        burst = burst.twinkling();
    }
    if data.has_trail {
        burst = burst.with_trail();
    }
    burst
}

const fn burst_shape(shape: ContractShape) -> BurstShape {
    match shape {
        ContractShape::SmallBall => BurstShape::SmallBall,
        ContractShape::LargeBall => BurstShape::LargeBall,
        ContractShape::Star => BurstShape::Star,
        ContractShape::Creeper => BurstShape::Creeper,
        ContractShape::Spray => BurstShape::Spray,
    }
}

const fn dye(colour: ContractDye) -> Dye {
    match colour {
        ContractDye::Black => Dye::Black,
        ContractDye::Red => Dye::Red,
        ContractDye::Green => Dye::Green,
        ContractDye::Brown => Dye::Brown,
        ContractDye::Blue => Dye::Blue,
        ContractDye::Purple => Dye::Purple,
        ContractDye::Cyan => Dye::Cyan,
        ContractDye::LightGray => Dye::LightGray,
        ContractDye::Gray => Dye::Gray,
        ContractDye::Pink => Dye::Pink,
        ContractDye::Lime => Dye::Lime,
        ContractDye::Yellow => Dye::Yellow,
        ContractDye::LightBlue => Dye::LightBlue,
        ContractDye::Magenta => Dye::Magenta,
        ContractDye::Orange => Dye::Orange,
        ContractDye::White => Dye::White,
    }
}
