use std::ops::ControlFlow;

use meow_contract::{BlockAt, Event, MAX_BLOCK_POSITIONS, Verdict};
use meow_player::{
    ActiveEffect, BlockBreak, BlockPlacement, Cause, ChatLine, Control, Craftwork, Damage, Death,
    Decision, Effect, GameMode, Impact, ItemStack, Level, MessageFormat, Owner, PlayerId,
    PlayerProfile, PlayerView, Struck, Terrain, Touch,
};

use crate::blocks;
use crate::check::{NAMESPACE, contract_mode, is_valid_world_pos};
use crate::running::RunningPlugin;
use crate::shelf::Shelf;

impl RunningPlugin {
    pub(crate) fn joined(&mut self, level: &mut Control<'_, Shelf>, player: PlayerId) {
        if self.hears("join") {
            self.tell(level, "join", Event::Join { player });
        }
    }

    pub(crate) fn left(
        &mut self,
        level: &mut Control<'_, Shelf>,
        player: PlayerId,
        profile: &PlayerProfile,
    ) {
        self.last_block.remove(&player);
        self.forget(player);
        self.close_open_menu(level, player);
        self.ledger.traces.forget(player);
        self.ledger
            .traces
            .displays
            .retain(|id| level.has_display(*id));
        if self.hears("leave") {
            let name = profile.name.clone();
            let owner = (!Level::is_puppet(player)).then(|| Owner::Player(profile.account()));
            self.ledger.departing = owner.map(|owner| (player, owner));
            self.tell(level, "leave", Event::Leave { player, name });
            self.ledger.departing = None;
        }
    }

    pub(crate) fn moved(
        &mut self,
        level: &mut Control<'_, Shelf>,
        player: PlayerId,
        from: [f32; 3],
    ) {
        if !self.hears("moved") {
            return;
        }
        let Some(position) = level.position(player) else {
            return;
        };
        let block = block_of(position);
        let previous = self
            .last_block
            .get(&player)
            .copied()
            .unwrap_or_else(|| block_of(from));
        if block == previous {
            return;
        }
        self.last_block.insert(player, block);
        self.tell(level, "moved", Event::Moved { player, position });
    }

    pub(crate) fn died(&mut self, level: &mut Control<'_, Shelf>, player: PlayerId, death: &Death) {
        if self.hears("death") {
            let killer = death.killer;
            self.ledger.cause = cause_name(death.cause);
            self.tell(level, "death", Event::Death { player, killer });
        }
    }

    pub(crate) fn respawned(&mut self, level: &mut Control<'_, Shelf>, player: PlayerId) {
        if self.hears("respawn") {
            self.tell(level, "respawn", Event::Respawn { player });
        }
    }

    pub(crate) fn swung(&mut self, level: &mut Control<'_, Shelf>, player: PlayerId) {
        if self.hears("swing") {
            self.tell(level, "swing", Event::Swing { player });
        }
    }

    pub(crate) fn was_hurt(
        &mut self,
        level: &mut Control<'_, Shelf>,
        player: PlayerId,
        damage: &Damage,
    ) {
        if self.hears("was_hurt") {
            let attacker = damage
                .cause
                .attacker()
                .filter(|attacker| *attacker != player);
            self.ledger.cause = cause_name(damage.cause);
            self.tell(
                level,
                "was_hurt",
                Event::WasHurt {
                    player,
                    attacker,
                    amount: damage.amount,
                },
            );
        }
    }

    pub(crate) fn used_item(&mut self, level: &mut Control<'_, Shelf>, player: PlayerId) {
        if !self.hears("use_item") {
            return;
        }
        let shared: &Level = level;
        let held = shared
            .player(player)
            .and_then(|session| session.inventory().held());
        if let Some(item) = held.and_then(|stack| name_of(shared, stack)) {
            self.tell(level, "use_item", Event::UseItem { player, item });
        }
    }

    pub(crate) fn released(
        &mut self,
        level: &mut Control<'_, Shelf>,
        player: PlayerId,
        stack: &ItemStack,
        ticks: u8,
    ) {
        if self.hears("release_item")
            && let Some(item) = name_of(level, stack)
        {
            let event = Event::ReleaseItem {
                player,
                item,
                ticks: u32::from(ticks),
            };
            self.tell(level, "release_item", event);
        }
    }

    pub(crate) fn consumed(
        &mut self,
        level: &mut Control<'_, Shelf>,
        player: PlayerId,
        stack: &ItemStack,
    ) {
        if self.hears("consume")
            && let Some(item) = name_of(level, stack)
        {
            self.tell(level, "consume", Event::Consume { player, item });
        }
    }

    pub(crate) fn clicked_player(
        &mut self,
        level: &mut Control<'_, Shelf>,
        player: PlayerId,
        other: PlayerId,
    ) {
        if self.hears("click_player") {
            self.tell(level, "click_player", Event::ClickPlayer { player, other });
        }
    }

    pub(crate) fn touched(
        &mut self,
        level: &mut Control<'_, Shelf>,
        player: PlayerId,
        display: u64,
        touch: Touch,
    ) {
        if self.ledger.traces.displays.contains(&display) && self.hears("touched") {
            self.tell(
                level,
                "touched",
                Event::Touched {
                    player,
                    display,
                    is_hit: touch == Touch::Hit,
                },
            );
        }
    }

    pub(crate) fn projectile_hit(&mut self, level: &mut Control<'_, Shelf>, impact: &Impact) {
        if !self.hears("projectile_hit") {
            return;
        }
        let (player, block) = match impact.struck {
            Struck::Player(player) => (Some(player), None),
            Struck::Block { position, .. } => (
                None,
                Some(blocks::block_at(&level.terrain(), position, vec![position])),
            ),
        };
        let event = Event::ProjectileHit {
            projectile: short(&impact.kind),
            thrower: impact.thrower,
            player,
            block,
            position: impact.position,
            velocity: impact.velocity,
        };
        self.tell(level, "projectile_hit", event);
    }

    pub(crate) fn jumped(&mut self, level: &mut Control<'_, Shelf>, player: PlayerId) {
        if self.hears("jump") {
            self.tell(level, "jump", Event::Jump { player });
        }
    }

    pub(crate) fn landed(&mut self, level: &mut Control<'_, Shelf>, player: PlayerId, blocks: f32) {
        if self.hears("land") {
            self.tell(level, "land", Event::Land { player, blocks });
        }
    }

    pub(crate) fn sneaked(
        &mut self,
        level: &mut Control<'_, Shelf>,
        player: PlayerId,
        is_sneaking: bool,
    ) {
        if self.hears("sneak") {
            self.tell(
                level,
                "sneak",
                Event::Sneak {
                    player,
                    is_sneaking,
                },
            );
        }
    }

    pub(crate) fn held(&mut self, level: &mut Control<'_, Shelf>, player: PlayerId, slot: u8) {
        if self.hears("hold_slot") {
            self.tell(level, "hold_slot", Event::HoldSlot { player, slot });
        }
    }

    pub(crate) fn broke(
        &mut self,
        level: &mut Control<'_, Shelf>,
        player: PlayerId,
        broken: &BlockBreak,
    ) {
        if !self.hears("broke_block") {
            return;
        }
        let positions = capped_positions(broken.position, &broken.positions);
        let block = blocks::block_of(&level.terrain(), broken.position, broken.block, positions);
        self.tell(level, "broke_block", Event::BrokeBlock { player, block });
    }

    pub(crate) fn placed(
        &mut self,
        level: &mut Control<'_, Shelf>,
        player: PlayerId,
        placed: &BlockPlacement,
    ) {
        if !self.hears("placed_block") {
            return;
        }
        let positions = capped_positions(placed.position, &placed.positions);
        let block = blocks::block_of(&level.terrain(), placed.position, placed.block, positions);
        self.tell(level, "placed_block", Event::PlacedBlock { player, block });
    }

    pub(crate) fn picked_up(
        &mut self,
        level: &mut Control<'_, Shelf>,
        player: PlayerId,
        stack: &ItemStack,
    ) {
        if self.hears("picked_up")
            && let Some(item) = name_of(level, stack)
        {
            let event = Event::PickedUp {
                player,
                item,
                count: u32::from(stack.count),
            };
            self.tell(level, "picked_up", event);
        }
    }

    pub(crate) fn crafted(
        &mut self,
        level: &mut Control<'_, Shelf>,
        player: PlayerId,
        work: &Craftwork,
    ) {
        if !self.hears("craft") {
            return;
        }
        for stack in &work.results {
            if let Some(item) = name_of(level, stack) {
                let event = Event::Craft {
                    player,
                    item,
                    count: u32::from(stack.count),
                };
                self.tell(level, "craft", event);
            }
        }
    }

    pub(crate) fn told(&mut self, level: &mut Control<'_, Shelf>, world: &str, message: &str) {
        if self.hears("told") {
            let event = Event::Told {
                world: world.to_owned(),
                message: message.to_owned(),
            };
            self.tell(level, "told", event);
        }
    }

    pub(crate) fn copy_failed(
        &mut self,
        level: &mut Control<'_, Shelf>,
        world: &str,
        reason: &str,
    ) {
        if self.hears("copy_failed") {
            let event = Event::CopyFailed {
                world: world.to_owned(),
                reason: reason.to_owned(),
            };
            self.tell(level, "copy_failed", event);
        }
    }

    pub(crate) fn camera_returned(&mut self, level: &mut Control<'_, Shelf>, player: PlayerId) {
        let owned = self.ledger.traces.scenes.remove(&player).is_some();
        if owned && self.hears("scene_ended") {
            self.tell(level, "scene_ended", Event::SceneEnded { player });
        }
    }

    pub(crate) fn sprinted(
        &mut self,
        level: &mut Control<'_, Shelf>,
        player: PlayerId,
        is_sprinting: bool,
    ) {
        if self.hears("sprint") {
            self.tell(
                level,
                "sprint",
                Event::Sprint {
                    player,
                    is_sprinting,
                },
            );
        }
    }

    pub(crate) fn swam(
        &mut self,
        level: &mut Control<'_, Shelf>,
        player: PlayerId,
        is_swimming: bool,
    ) {
        if self.hears("swim") {
            self.tell(
                level,
                "swim",
                Event::Swim {
                    player,
                    is_swimming,
                },
            );
        }
    }

    pub(crate) fn glided(
        &mut self,
        level: &mut Control<'_, Shelf>,
        player: PlayerId,
        is_gliding: bool,
    ) {
        if self.hears("glide") {
            self.tell(level, "glide", Event::Glide { player, is_gliding });
        }
    }

    pub(crate) fn flew(
        &mut self,
        level: &mut Control<'_, Shelf>,
        player: PlayerId,
        is_flying: bool,
    ) {
        if self.hears("fly") {
            self.tell(level, "fly", Event::Fly { player, is_flying });
        }
    }

    pub(crate) fn changed_mode(
        &mut self,
        level: &mut Control<'_, Shelf>,
        player: PlayerId,
        mode: GameMode,
    ) {
        if self.hears("change_mode") {
            self.tell(
                level,
                "change_mode",
                Event::ChangeMode {
                    player,
                    mode: contract_mode(mode),
                },
            );
        }
    }

    pub(crate) fn opened(
        &mut self,
        level: &mut Control<'_, Shelf>,
        player: PlayerId,
        block: BlockAt,
    ) {
        if self.hears("open_container") {
            self.tell(
                level,
                "open_container",
                Event::OpenContainer { player, block },
            );
        }
    }

    pub(crate) fn closed(
        &mut self,
        level: &mut Control<'_, Shelf>,
        player: PlayerId,
        block: BlockAt,
    ) {
        if self.hears("close_container") {
            self.tell(
                level,
                "close_container",
                Event::CloseContainer { player, block },
            );
        }
    }

    pub(crate) fn wrote_sign(
        &mut self,
        level: &mut Control<'_, Shelf>,
        player: PlayerId,
        block: BlockAt,
    ) {
        if self.hears("wrote_sign") {
            self.tell(level, "wrote_sign", Event::WroteSign { player, block });
        }
    }

    pub(crate) fn may_say(&mut self, player: &PlayerView<'_, ()>, line: &ChatLine) -> Decision {
        if !self.hears("chat") {
            return Decision::Allow;
        }
        let event = Event::Chat {
            player: player.id,
            message: line.message.clone(),
        };
        decision(self.judge(player, None, None, "chat", event))
    }

    pub(crate) fn format_message(
        &mut self,
        level: &Level,
        message: MessageFormat<'_>,
    ) -> ControlFlow<Option<String>> {
        let name = match message {
            MessageFormat::Join(_) => "join_message",
            MessageFormat::Leave(_) => "leave_message",
            MessageFormat::Chat(..) => "chat_format",
            MessageFormat::Death(..) => "death_message",
        };
        if !self.hears(name) {
            return ControlFlow::Continue(());
        }
        let (event, players) = match message {
            MessageFormat::Join(player) => (Event::JoinMessage { player }, [Some(player), None]),
            MessageFormat::Leave(name) => (
                Event::LeaveMessage {
                    name: name.to_owned(),
                },
                [None, None],
            ),
            MessageFormat::Chat(player, message) => (
                Event::ChatFormat {
                    player,
                    message: message.to_owned(),
                },
                [Some(player), None],
            ),
            MessageFormat::Death(player, death) => (
                Event::DeathMessage {
                    player,
                    killer: death.killer,
                    cause: cause_name(death.cause).to_owned(),
                },
                [Some(player), death.killer],
            ),
        };
        match self.inspect_message(level, name, event, players) {
            Verdict::Say(text) => ControlFlow::Break(Some(text)),
            Verdict::Allow => ControlFlow::Continue(()),
            _ => ControlFlow::Break(None),
        }
    }

    pub(crate) fn may_break(
        &mut self,
        player: &PlayerView<'_, ()>,
        terrain: &Terrain<'_>,
        broken: &mut BlockBreak,
    ) -> Decision {
        if !self.hears("break_block") {
            return Decision::Allow;
        }
        let Some(positions) = unique_positions(broken.position, &broken.positions) else {
            return Decision::refuse("Too many blocks change at once");
        };
        let event = Event::BreakBlock {
            player: player.id,
            block: blocks::block_of(terrain, broken.position, broken.block, positions),
        };
        match self.judge(player, None, Some(terrain), "break_block", event) {
            Verdict::AllowWithoutDrops => {
                broken.drops.clear();
                Decision::Allow
            }
            Verdict::AllowWith(changes) => {
                if changes.without_drops {
                    broken.drops.clear();
                }
                Decision::Allow
            }
            other => decision(other),
        }
    }

    pub(crate) fn may_place(
        &mut self,
        player: &PlayerView<'_, ()>,
        terrain: &Terrain<'_>,
        placed: &BlockPlacement,
    ) -> Decision {
        if !self.hears("place_block") {
            return Decision::Allow;
        }
        let Some(positions) = unique_positions(placed.position, &placed.positions) else {
            return Decision::refuse("Too many blocks change at once");
        };
        let event = Event::PlaceBlock {
            player: player.id,
            block: blocks::block_of(terrain, placed.position, placed.block, positions),
        };
        decision(self.judge(player, None, Some(terrain), "place_block", event))
    }

    pub(crate) fn may_click(
        &mut self,
        player: &PlayerView<'_, ()>,
        terrain: &Terrain<'_>,
        position: [i32; 3],
    ) -> Decision {
        if !self.hears("click_block") {
            return Decision::Allow;
        }
        let block = blocks::block_at(terrain, position, vec![position]);
        let event = Event::ClickBlock {
            player: player.id,
            block,
        };
        decision(self.judge(player, None, Some(terrain), "click_block", event))
    }

    pub(crate) fn may_run(&mut self, player: &PlayerView<'_, ()>, line: &str) -> Decision {
        if !self.hears("run_command") {
            return Decision::Allow;
        }
        let event = Event::RunCommand {
            player: player.id,
            line: line.trim_start_matches('/').to_owned(),
        };
        decision(self.judge(player, None, None, "run_command", event))
    }

    pub(crate) fn may_throw(&mut self, player: &PlayerView<'_, ()>, kind: &str) -> Decision {
        if !self.hears("throw_projectile") {
            return Decision::Allow;
        }
        let event = Event::ThrowProjectile {
            player: player.id,
            projectile: short(kind),
        };
        decision(self.judge(player, None, None, "throw_projectile", event))
    }

    pub(crate) fn may_blast(
        &mut self,
        terrain: &Terrain<'_>,
        position: [f32; 3],
        power: f32,
    ) -> Decision {
        if !self.hears("explosion") {
            return Decision::Allow;
        }
        let event = Event::Explosion { position, power };
        decision(self.judge_place(terrain, "explosion", event))
    }

    pub(crate) fn slept(
        &mut self,
        level: &mut Control<'_, Shelf>,
        player: PlayerId,
        block: BlockAt,
    ) {
        if self.hears("sleep") {
            self.tell(level, "sleep", Event::Sleep { player, block });
        }
    }

    pub(crate) fn woke(&mut self, level: &mut Control<'_, Shelf>, player: PlayerId) {
        if self.hears("wake") {
            self.tell(level, "wake", Event::Wake { player });
        }
    }

    pub(crate) fn affected(
        &mut self,
        level: &mut Control<'_, Shelf>,
        player: PlayerId,
        active: ActiveEffect,
    ) {
        if self.hears("effect_added") {
            self.tell(
                level,
                "effect_added",
                Event::EffectAdded {
                    player,
                    effect: active.effect.name().to_owned(),
                    level: active.level,
                    ticks: active.ticks,
                },
            );
        }
    }

    pub(crate) fn recovered(
        &mut self,
        level: &mut Control<'_, Shelf>,
        player: PlayerId,
        effect: Effect,
    ) {
        if self.hears("effect_ended") {
            self.tell(
                level,
                "effect_ended",
                Event::EffectEnded {
                    player,
                    effect: effect.name().to_owned(),
                },
            );
        }
    }

    pub(crate) fn healed(&mut self, level: &mut Control<'_, Shelf>, player: PlayerId, amount: f32) {
        if self.hears("healed") {
            self.tell(level, "healed", Event::Healed { player, amount });
        }
    }

    pub(crate) fn levelled(
        &mut self,
        level: &mut Control<'_, Shelf>,
        player: PlayerId,
        before: u16,
        now: u16,
    ) {
        if self.hears("level_changed") {
            let event = Event::LevelChanged {
                player,
                before,
                level: now,
            };
            self.tell(level, "level_changed", event);
        }
    }

    pub(crate) fn may_teleport(
        &mut self,
        player: &PlayerView<'_, ()>,
        position: [f32; 3],
    ) -> Decision {
        if !self.hears("teleport") {
            return Decision::Allow;
        }
        let event = Event::Teleport {
            player: player.id,
            position,
        };
        decision(self.judge(player, None, None, "teleport", event))
    }

    pub(crate) fn may_drop(&mut self, player: &PlayerView<'_, ()>, item: &str) -> Decision {
        if !self.hears("drop_item") {
            return Decision::Allow;
        }
        let event = Event::DropItem {
            player: player.id,
            item: item.to_owned(),
        };
        decision(self.judge(player, None, None, "drop_item", event))
    }

    pub(crate) fn may_pick_up(&mut self, player: &PlayerView<'_, ()>, item: &str) -> Decision {
        if !self.hears("pick_up_item") {
            return Decision::Allow;
        }
        let event = Event::PickUpItem {
            player: player.id,
            item: item.to_owned(),
        };
        match self.judge(player, None, None, "pick_up_item", event) {
            Verdict::Deny(_) => Decision::refuse(""),
            _ => Decision::Allow,
        }
    }

    pub(crate) fn may_move_items(&mut self, player: &PlayerView<'_, ()>) -> Decision {
        if !self.hears("move_items") {
            return Decision::Allow;
        }
        let event = Event::MoveItems { player: player.id };
        decision(self.judge(player, None, None, "move_items", event))
    }

    pub(crate) fn may_hurt(
        &mut self,
        victim: &PlayerView<'_, ()>,
        attacker: Option<&PlayerView<'_, ()>>,
        damage: &mut Damage,
    ) -> Decision {
        if !self.hears("hurt") {
            return Decision::Allow;
        }
        self.ledger.cause = cause_name(damage.cause);
        let event = Event::Hurt {
            player: victim.id,
            attacker: attacker.map(|attacker| attacker.id),
            amount: damage.amount,
        };
        match self.judge(victim, attacker, None, "hurt", event) {
            Verdict::AllowWith(changes) => {
                if let Some(amount) = changes.damage
                    && amount.is_finite()
                    && amount >= 0.0
                {
                    damage.amount = amount;
                }
                if changes.without_critical {
                    damage.is_critical = false;
                }
                Decision::Allow
            }
            other => decision(other),
        }
    }

    pub(crate) fn may_die(&mut self, player: &PlayerView<'_, ()>, death: &mut Death) -> Decision {
        if !self.hears("dying") {
            return Decision::Allow;
        }
        let event = Event::Dying {
            player: player.id,
            killer: death.killer,
        };
        match self.judge(player, None, None, "dying", event) {
            Verdict::AllowWith(changes) => {
                if changes.keep_items {
                    death.keeps_items = true;
                }
                if let Some(place) = changes.respawn_at
                    && is_valid_world_pos(place)
                {
                    death.respawn = place;
                    death.respawns_at_once = true;
                }
                Decision::Allow
            }
            other => decision(other),
        }
    }
}

fn name_of(level: &Level, stack: &ItemStack) -> Option<String> {
    level.item_name(stack).map(short)
}

fn short(name: &str) -> String {
    name.strip_prefix(NAMESPACE).unwrap_or(name).to_owned()
}

fn decision(verdict: Verdict) -> Decision {
    match verdict {
        Verdict::Deny(reason) => Decision::refuse(reason),
        _ => Decision::Allow,
    }
}

fn unique_positions(clicked: [i32; 3], raw: &[[i32; 3]]) -> Option<Vec<[i32; 3]>> {
    let mut positions = Vec::with_capacity(raw.len().min(MAX_BLOCK_POSITIONS));
    positions.push(clicked);
    for &position in raw {
        if !positions.contains(&position) {
            if positions.len() >= MAX_BLOCK_POSITIONS {
                return None;
            }
            positions.push(position);
        }
    }
    Some(positions)
}

fn capped_positions(clicked: [i32; 3], raw: &[[i32; 3]]) -> Vec<[i32; 3]> {
    let mut positions = Vec::with_capacity(raw.len().min(MAX_BLOCK_POSITIONS));
    positions.push(clicked);
    for &position in raw {
        if positions.len() >= MAX_BLOCK_POSITIONS {
            break;
        }
        if !positions.contains(&position) {
            positions.push(position);
        }
    }
    positions
}

fn cause_name(cause: Cause) -> &'static str {
    match cause {
        Cause::Attack(_) => "attack",
        Cause::Projectile(_) => "projectile",
        Cause::Explosion(_) => "explosion",
        Cause::Fire => "fire",
        Cause::Fall => "fall",
        Cause::Void => "void",
        Cause::Other("") => "other",
        Cause::Other(name) => name,
    }
}

#[allow(clippy::cast_possible_truncation)]
fn block_of(position: [f32; 3]) -> [i32; 3] {
    position.map(|axis| axis.floor() as i32)
}
