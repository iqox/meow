use meow::*;

#[event]
fn join(player: Player) {
    player.message(format!("Welcome, {}!", player.name()));
}

#[event]
fn chat(player: Player, message: String) -> Answer {
    if message == "ping" {
        player.message("Pong!");
    }
    allow()
}

#[command("Heals you")]
fn heal(player: Player, amount: Option<u8>) {
    player.heal(amount.unwrap_or(20));
}
