use meow_contract::{AimData, Order, Question, Reply};
use meow_player::{
    Control, FULL_FOOD, HOTBAR_SLOTS, INVENTORY_SLOTS, Level, MAX_AIM_DISTANCE, MAX_GIVEN_ITEMS,
    MAX_SIDEBAR_LINES, PlayerId, Sidebar, Sound, Struck, Title, Zone,
};

use crate::blocks;
use crate::bots;
use crate::buildings;
use crate::camera;
use crate::check::{
    Ledger, MAX_SCREEN_TEXT_BYTES, MAX_STACK_COUNT, MAX_TEXT_BYTES, build_item, contract_mode,
    game_mode, is_valid_block_pos, is_valid_sound, item_data, resolve_block, resolve_item,
};
use crate::combat;
use crate::displays;
use crate::fireworks;
use crate::maps;
use crate::menu;
use crate::players;
use crate::replays;
use crate::saved;
use crate::scene;
use crate::shelf::Shelf;
use crate::world;
use crate::worlds;

const MAX_TIMERS: usize = 1_024;

pub(crate) fn obey(
    level: &mut Control<'_, Shelf>,
    ledger: &mut Ledger,
    plugin: &str,
    start: u64,
    order: Order,
) {
    match order {
        Order::Message(id, text) => {
            if text.len() <= MAX_TEXT_BYTES {
                level.tell(id, text);
            }
        }
        Order::Broadcast(text) => {
            if text.len() <= MAX_TEXT_BYTES {
                level.broadcast(text);
            }
        }
        Order::Heal(id, amount) => {
            if amount.is_finite()
                && amount > 0.0
                && let Some(mut player) = level.player(id)
            {
                player.heal(amount);
            }
        }
        Order::Teleport(id, place) => {
            if place.iter().all(|axis| axis.is_finite())
                && let Some(mut player) = level.player(id)
            {
                player.teleport(place);
            }
        }
        Order::TeleportFacing(id, place, rotation) => {
            if let Some(mut player) = level.player(id) {
                player.teleport_facing(place, rotation);
            }
        }
        Order::Wake { timer, ticks } => {
            if ledger.timers.len() < MAX_TIMERS {
                let due = level.now().saturating_add(u64::from(ticks.max(1)));
                ledger.timers.insert((due, timer));
            } else {
                tracing::warn!(
                    plugin,
                    "a plugin has more than {MAX_TIMERS} timers, one was left out"
                );
            }
        }
        Order::Title(id, title) => {
            if title.text.len() > MAX_SCREEN_TEXT_BYTES
                || title.subtitle.len() > MAX_SCREEN_TEXT_BYTES
            {
                return;
            }
            if let Some(mut player) = level.player(id) {
                let [fade_in, stay, fade_out] = title.times;
                let shown = Title::new(title.text)
                    .subtitle(title.subtitle)
                    .times(fade_in, stay, fade_out);
                player.show_title(&shown);
            }
        }
        Order::ActionBar(id, text) => {
            if text.len() <= MAX_SCREEN_TEXT_BYTES
                && let Some(mut player) = level.player(id)
            {
                player.show_action_bar(text);
            }
        }
        Order::Sidebar(id, title, lines) => {
            if title.len() > MAX_SCREEN_TEXT_BYTES
                || lines.len() > MAX_SIDEBAR_LINES
                || lines.iter().any(|line| line.len() > MAX_SCREEN_TEXT_BYTES)
            {
                return;
            }
            if let Some(mut player) = level.player(id) {
                let sidebar = lines.into_iter().fold(Sidebar::new(title), Sidebar::line);
                player.show_sidebar(&sidebar);
                ledger.traces.sidebars.insert(id, sidebar);
            }
        }
        Order::HideSidebar(id) => {
            if let Some(mut player) = level.player(id) {
                player.hide_sidebar();
                ledger.traces.sidebars.remove(&id);
            }
        }
        Order::Sound(id, name) => {
            if level.player(id).is_none() {
                return;
            }
            if !is_valid_sound(&name) {
                ledger.unknowns.note(plugin, "sound", &name);
                return;
            }
            if let Some(mut player) = level.player(id) {
                player.play_sound(&Sound::new(name));
            }
        }
        Order::SetGameMode(id, mode) => {
            if let Some(mut player) = level.player(id) {
                player.set_game_mode(game_mode(mode));
            }
        }
        Order::KeepState(id) => {
            if let Some(mut player) = level.player(id) {
                player.keep_state();
            }
        }
        Order::RestoreState(id) => {
            if let Some(mut player) = level.player(id) {
                player.restore_state();
            }
        }
        Order::Give(id, item) => {
            if level.player(id).is_none() {
                return;
            }
            if let Some(stack) = build_item(
                level,
                plugin,
                &ledger.traces.maps,
                &mut ledger.unknowns,
                &item,
                MAX_GIVEN_ITEMS,
            ) && let Some(mut player) = level.player(id)
            {
                player.give_or_drop(stack);
            }
        }
        Order::SetItem(id, slot, item) => {
            let slot = usize::from(slot);
            if slot >= INVENTORY_SLOTS || level.player(id).is_none() {
                return;
            }
            let stack = match item {
                Some(item) => {
                    let Some(stack) = build_item(
                        level,
                        plugin,
                        &ledger.traces.maps,
                        &mut ledger.unknowns,
                        &item,
                        i32::from(MAX_STACK_COUNT),
                    ) else {
                        return;
                    };
                    Some(stack)
                }
                None => None,
            };
            if let Some(mut player) = level.player(id) {
                player.set_item(slot, stack);
            }
        }
        Order::Hold(id, slot) => {
            if slot < HOTBAR_SLOTS
                && let Some(mut player) = level.player(id)
            {
                player.hold(slot);
            }
        }
        Order::ClearItems(id) => {
            if let Some(mut player) = level.player(id) {
                player.clear_items();
            }
        }
        Order::Fill(from, to, name) => {
            if !is_valid_block_pos(from) || !is_valid_block_pos(to) {
                return;
            }
            if let Some(block) = resolve_block(level, plugin, &mut ledger.unknowns, &name) {
                blocks::fill(level, ledger, plugin, start, Zone::between(from, to), block);
            }
        }
        Order::Menu(id, data) => {
            menu::show(level, ledger, plugin, start, id, data);
        }
        Order::Sleep(timer) => ledger.timers.retain(|(_, waiting)| *waiting != timer),
        Order::Data(data) => {
            saved::request(level, ledger, plugin, start, data);
        }
        Order::SetArmour(id, piece, item) => {
            combat::set_armour(level, ledger, plugin, id, piece, item);
        }
        Order::AddEffect(id, name, amplifier, ticks) => {
            if let Some(effect) = combat::known_effect(ledger, plugin, &name)
                && let Some(mut player) = level.player(id)
            {
                player.add_effect(effect, amplifier, u64::from(ticks));
            }
        }
        Order::AddEffectWithoutParticles(id, name, amplifier, ticks) => {
            if let Some(effect) = combat::known_effect(ledger, plugin, &name)
                && let Some(mut player) = level.player(id)
            {
                player.add_effect_without_particles(effect, amplifier, u64::from(ticks));
            }
        }
        Order::ClearEffects(id) => {
            if let Some(mut player) = level.player(id) {
                player.clear_effects();
            }
        }
        Order::SetFood(id, food) => {
            if food <= FULL_FOOD
                && let Some(mut player) = level.player(id)
            {
                player.set_food(food);
            }
        }
        Order::Push(id, velocity) => combat::push(level, id, velocity),
        Order::Hurt(id, amount) => combat::hurt(level, id, amount),
        Order::CoolDown(id, name, ticks) => {
            if level.player(id).is_none() {
                return;
            }
            if resolve_item(level, plugin, &mut ledger.unknowns, &name).is_some()
                && let Some(mut player) = level.player(id)
            {
                player.cool_down(&name, ticks);
            }
        }
        Order::Throw(id, projectile, speed) => {
            combat::throw(level, ledger, plugin, id, projectile, speed);
        }
        Order::SetScore(id, score) => level.set_score(id, score),
        Order::Explode(position, power) => combat::explode(level, ledger, plugin, position, power),
        Order::ShowHealthBelowNames(label) => {
            if label.len() <= MAX_SCREEN_TEXT_BYTES {
                level.show_health_below_names(label.clone());
                ledger.traces.health_label = Some(label);
            }
        }
        Order::ShowScoresInList(title) => {
            if title.len() <= MAX_SCREEN_TEXT_BYTES {
                level.show_scores_in_list(title.clone());
                ledger.traces.list_title = Some(title);
            }
        }
        Order::HideHealthBelowNames => {
            level.hide_health_below_names();
            ledger.traces.health_label = None;
        }
        Order::HideScoresInList => {
            level.hide_scores_in_list();
            ledger.traces.list_title = None;
        }
        Order::SetCombat(rules) => combat::set_combat(level, ledger, rules),
        Order::SetBlock(position, name, properties) => {
            if !is_valid_block_pos(position) {
                return;
            }
            if let Some(block) =
                blocks::resolve_block_with(level, plugin, &mut ledger.unknowns, &name, &properties)
            {
                let zone = Zone::between(position, position);
                blocks::fill(level, ledger, plugin, start, zone, block);
            }
        }
        Order::TurnOff(_) | Order::AddItem(_) | Order::AddBlock(_) => {
            ledger.unknowns.note_outside_prepare(plugin);
        }
        Order::Steer(id, steering) => bots::steer(level, ledger, id, steering),
        Order::Swing(id) => bots::swing(level, ledger, id),
        Order::RemoveBot(id) => bots::remove(level, ledger, id),
        Order::PauseHunger(id, is_paused) => {
            if let Some(mut player) = level.player(id) {
                player.pause_hunger(is_paused);
            }
        }
        Order::SetDisplayText(id, text) => displays::set_text(level, ledger, id, text),
        Order::MoveDisplay(id, position) => displays::move_to(level, ledger, id, position),
        Order::RemoveDisplay(id) => displays::remove(level, ledger, id),
        Order::SetWeather(weather) => scene::set_weather(level, weather),
        Order::SetTime(ticks) => level.set_time(ticks),
        Order::ShowParticle(name, position) => {
            scene::show_particle(level, ledger, plugin, name, position);
        }
        Order::Explosion(data) => combat::explosion(level, ledger, plugin, data),
        Order::ShowChest(id, data) => {
            menu::show_chest(level, ledger, plugin, start, id, data);
        }
        Order::CloseChest(id) => menu::close_chest(level, ledger, id),
        Order::WriteSign(position, text) => world::write_sign(level, position, text),
        Order::SetChestItem(position, slot, item) => {
            world::set_chest_item(level, ledger, plugin, position, slot, item);
        }
        Order::PlaySound(name, position) => {
            world::play_sound(level, ledger, plugin, name, position);
        }
        Order::KeepLoaded(from, to) => world::keep_loaded(level, ledger, plugin, from, to),
        Order::CloseCopy(name) => worlds::close_copy(level, name),
        Order::TellWorld(world, message) => {
            worlds::tell_world(level, ledger, plugin, world, message);
        }
        Order::PlayScene(id, data) => camera::play_scene(level, ledger, id, data),
        Order::ReleaseCamera(id) => camera::release_camera(level, ledger, id),
        Order::ForgetReplay(handle) => replays::forget_replay(ledger, handle),
        Order::SetReplaySpeed(handle, speed) => replays::set_speed(level, ledger, handle, speed),
        Order::JumpReplay(handle, tick) => replays::jump(level, ledger, handle, tick),
        Order::StopReplay(handle) => replays::stop_playback(level, ledger, handle),
        Order::DrawMap(name, data) => maps::draw(level, ledger, plugin, name, data),
        Order::EraseMap(name) => maps::erase(level, ledger, plugin, name),
        Order::ShowLightning(position) => scene::show_lightning(level, ledger, plugin, position),
        Order::ClearDroppedItems(from, to) => world::clear_dropped_items(level, from, to),
        Order::DropItem(position, item) => world::drop_item(
            level,
            ledger,
            plugin,
            position,
            item,
            [0.0; 3],
            meow_player::SCATTERED_PICKUP_DELAY as u32,
        ),
        Order::DropItemWithMotion(position, item, velocity, delay) => {
            world::drop_item(level, ledger, plugin, position, item, velocity, delay);
        }
        Order::ShowDust(colour, position) => {
            scene::show_dust(level, ledger, plugin, colour, position);
        }
        Order::LaunchFirework(data) => fireworks::launch(level, ledger, plugin, data),
        Order::PasteBuilding {
            id,
            position,
            quarters,
            mirrored,
        } => buildings::paste(level, ledger, plugin, id, position, quarters, mirrored),
        Order::ForgetBuilding(id) => buildings::forget(ledger, id),
        Order::SetFog(id, fog) => {
            if let Some(mut player) = level.player(id) {
                player.set_fog(fog);
            }
        }
        Order::CloseForms(id) => level.close_all_forms(id),
        Order::SetNaturalRegeneration(id, enabled) => {
            if let Some(mut player) = level.player(id) {
                player.set_natural_regeneration(enabled);
            }
        }
        Order::ShowForm(id, form, title, fields) => {
            menu::show_form(level, ledger, (plugin, start), id, (form, title, fields))
        }
        other => players::obey(level, ledger, plugin, other),
    }
}

pub(crate) fn answer(
    level: &mut Control<'_, Shelf>,
    ledger: &mut Ledger,
    plugin: &str,
    question: Question,
) -> Reply {
    let shared: &Level = level;
    let told = match question {
        Question::Players => Some(Reply::Players(level.players())),
        Question::Name(id) => shared.name_of(id).map(|name| Reply::Text(name.to_owned())),
        Question::IsSneaking(id) => shared
            .player(id)
            .map(|player| Reply::Bool(player.pose().sneaking)),
        Question::IsFlying(id) => shared
            .player(id)
            .map(|player| Reply::Bool(player.is_flying())),
        Question::AccountId(id) => shared
            .profile(id)
            .filter(|_| !Level::is_puppet(id))
            .map(|profile| Reply::Text(profile.account().label())),
        Question::DevicePlatform(id) => shared
            .player(id)
            .and_then(|player| player.client_controls().platform)
            .map(|platform| Reply::Text(platform.name().to_owned())),
        Question::InputMode(id) => shared
            .player(id)
            .and_then(|player| player.client_controls().input)
            .map(|mode| Reply::Text(mode.name().to_owned())),
        Question::Locale(id) => shared
            .player(id)
            .and_then(|player| player.locale())
            .map(|locale| Reply::Text(locale.to_string())),
        Question::HasEffect(id, name) => shared.player(id).and_then(|player| {
            crate::combat::known_effect(ledger, plugin, &name)
                .map(|effect| Reply::Bool(player.effect(effect).is_some()))
        }),
        Question::Position(id) => shared.position(id).map(Reply::Position),
        Question::Health(id) => shared
            .player(id)
            .map(|player| Reply::Number(player.health())),
        Question::Block(position) => {
            blocks::seen_block(&shared.terrain(), position).map(Reply::Block)
        }
        Question::World => Some(Reply::Text(shared.name().to_string())),
        Question::GameMode(id) => shared
            .player(id)
            .map(|player| Reply::GameMode(contract_mode(player.game_mode()))),
        Question::HeldItem(id) => shared
            .player(id)
            .and_then(|player| player.inventory().held())
            .and_then(|stack| item_data(stack, shared.item_name(stack)))
            .map(Reply::Item),
        Question::IsMainWorld => Some(Reply::Bool(shared.name().is_main())),
        Question::Options
        | Question::ReadConfig(_)
        | Question::HasConfig(_)
        | Question::ConfigNames(_) => None,
        Question::TakeItem(id, name, count) => {
            if level.player(id).is_none()
                || resolve_item(level, plugin, &mut ledger.unknowns, &name).is_none()
            {
                return Reply::Bool(false);
            }
            let taken = level
                .player(id)
                .is_some_and(|mut player| player.take_item(&name, count));
            Some(Reply::Bool(taken))
        }
        Question::CountItem(id, name) => {
            if shared.player(id).is_none() {
                return Reply::Count(0);
            }
            let Some(stack) = resolve_item(level, plugin, &mut ledger.unknowns, &name) else {
                return Reply::Count(0);
            };
            let count = shared
                .player(id)
                .map_or(0, |player| player.inventory().count_item(stack.network_id));
            Some(Reply::Count(count))
        }
        Question::IsCoolingDown(id, name) => {
            if shared.player(id).is_none() {
                return Reply::Bool(false);
            }
            let Some(stack) = resolve_item(level, plugin, &mut ledger.unknowns, &name) else {
                return Reply::Bool(false);
            };
            let cooling = shared
                .player(id)
                .is_some_and(|player| player.is_cooling_down(stack.network_id));
            Some(Reply::Bool(cooling))
        }
        Question::LookDirection(id) => shared
            .player(id)
            .map(|player| Reply::Direction(player.aim().1)),
        Question::SpawnMob(kind, position) => Some(Reply::Bool(
            kind.len() <= 64 && level.spawn_mob(&kind, position).is_some(),
        )),
        Question::SpawnBot(data) => bots::spawn(level, ledger, plugin, data).map(Reply::Player),
        Question::IsBot(id) => shared.player(id).map(|_| Reply::Bool(Level::is_puppet(id))),
        Question::Rotation(id) => shared.player(id).map(|player| {
            let [pitch, yaw, _] = player.rotation();
            Reply::Rotation([pitch, yaw])
        }),
        Question::ShowDisplay(data) => {
            displays::show(level, ledger, plugin, data).map(Reply::Display)
        }
        Question::Time => Some(Reply::Time(shared.time())),
        Question::Cause => Some(Reply::Text(ledger.cause.to_owned())),
        Question::IsLoaded(position) => {
            Some(Reply::Bool(world::is_loaded(&shared.terrain(), position)))
        }
        Question::OpenCopy(template) => {
            worlds::open_copy(level, ledger, plugin, template).map(Reply::Text)
        }
        Question::IsCopy => Some(Reply::Bool(shared.name().is_copy())),
        Question::StartRecording(from, to, ticks) => {
            replays::start_recording(level, ledger, from, to, ticks).map(Reply::Recording)
        }
        Question::StopRecording(handle) => {
            replays::stop_recording(level, ledger, handle).map(Reply::Replay)
        }
        Question::PlayReplay(handle) => {
            replays::play_replay(level, ledger, handle).map(Reply::Playback)
        }
        Question::ReplayTick(handle) => replays::tick(shared, ledger, handle).map(Reply::Tick),
        Question::ShowRichDisplay(data) => {
            displays::show_rich(level, ledger, plugin, data).map(Reply::Display)
        }
        Question::AimsAt(id, distance) => aims_at(level, id, distance).map(Reply::Aim),
        Question::IsOperator(id) => shared
            .player(id)
            .map(|player| Reply::Bool(player.is_operator())),
        Question::CopyBuilding(from, to) => {
            buildings::copy(level, ledger, from, to).map(Reply::Building)
        }
    };
    told.unwrap_or(Reply::Nothing)
}

fn aims_at(level: &mut Control<'_, Shelf>, id: PlayerId, distance: f32) -> Option<AimData> {
    if !distance.is_finite() || distance <= 0.0 || distance > MAX_AIM_DISTANCE {
        return None;
    }
    let aim = level.player(id)?.aims_at(distance)?;
    let (player, block) = match aim.struck {
        Struck::Mob(_) => (None, None),
        Struck::Player(other) => (Some(other), None),
        Struck::Block { position, .. } => (
            None,
            Some(blocks::block_at(&level.terrain(), position, vec![position])),
        ),
    };
    Some(AimData {
        player,
        block,
        distance: aim.distance,
    })
}
