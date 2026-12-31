use meow_contract::{
    BarColour as ContractColour, BarStyle as ContractStyle, BossBarData, HudElement as ContractHud,
    InputLock as ContractLock, ItemData, Order, ShakeKind as ContractShake,
};
use meow_player::{
    BarColour, BarStyle, BossBar, Control, Experience, Fade, HIGHEST_LEVEL, HIGHEST_MAX_HEALTH,
    HudElement, InputLock, LONGEST_SCENE_STEP_TICKS, PlayerId, ShakeKind,
};

use crate::check::{
    Ledger, MAX_NAME_BYTES, MAX_SCREEN_TEXT_BYTES, MAX_STACK_COUNT, MAX_TEXT_BYTES, build_item,
    is_valid_sound, is_valid_world_pos,
};
use crate::combat::{MAX_PUSH, known_effect};
use crate::shelf::Shelf;

const MAX_HUD_ELEMENTS: usize = 13;
const MAX_INPUT_LOCKS: usize = 11;
pub(crate) const MAX_SHAKE_INTENSITY: f32 = 4.0;
pub(crate) const MAX_FADE_TICKS: u32 = 200;
const MAX_MOVEMENT_SPEED: f32 = 10.0;
const MAX_ADDRESS_BYTES: usize = 255;
const MAX_TOOL_BLOWS: u32 = 10_000;

pub(crate) fn obey(
    level: &mut Control<'_, Shelf>,
    ledger: &mut Ledger,
    plugin: &str,
    order: Order,
) {
    match order {
        Order::ShowBossBar(id, data) => show_boss_bar(level, ledger, id, data),
        Order::HideBossBar(id) => {
            ledger.traces.boss_bars.remove(&id);
            if let Some(mut player) = level.player(id) {
                player.hide_boss_bar();
            }
        }
        Order::ShowToast(id, title, text) => {
            if title.len() <= MAX_SCREEN_TEXT_BYTES
                && text.len() <= MAX_SCREEN_TEXT_BYTES
                && let Some(mut player) = level.player(id)
            {
                player.show_toast(title, text);
            }
        }
        Order::ShowPopup(id, text) => {
            if text.len() <= MAX_SCREEN_TEXT_BYTES
                && let Some(mut player) = level.player(id)
            {
                player.show_popup(text);
            }
        }
        Order::ShowTip(id, text) => {
            if text.len() <= MAX_SCREEN_TEXT_BYTES
                && let Some(mut player) = level.player(id)
            {
                player.show_tip(text);
            }
        }
        Order::ClearTitle(id) => {
            if let Some(mut player) = level.player(id) {
                player.clear_title();
            }
        }
        Order::StopSound(id, name) => {
            if level.player(id).is_none() {
                return;
            }
            if !is_valid_sound(&name) {
                ledger.unknowns.note(plugin, "sound", &name);
                return;
            }
            if let Some(mut player) = level.player(id) {
                player.stop_sound(name);
            }
        }
        Order::StopAllSounds(id) => {
            if let Some(mut player) = level.player(id) {
                player.stop_all_sounds();
            }
        }
        Order::ShakeCamera(id, kind, intensity, ticks) => {
            if intensity.is_finite()
                && intensity > 0.0
                && intensity <= MAX_SHAKE_INTENSITY
                && ticks > 0
                && u64::from(ticks) <= LONGEST_SCENE_STEP_TICKS
                && let Some(mut player) = level.player(id)
            {
                player.shake_camera(shake_kind(kind), intensity, u64::from(ticks));
            }
        }
        Order::HideHud(id, elements) => {
            if elements.is_empty() || elements.len() > MAX_HUD_ELEMENTS {
                return;
            }
            let elements: Vec<HudElement> = elements.into_iter().map(hud_element).collect();
            if let Some(mut player) = level.player(id) {
                player.hide_hud(&elements);
                ledger.traces.hidden_hud.insert(id);
            }
        }
        Order::ShowHud(id) => {
            ledger.traces.hidden_hud.remove(&id);
            if let Some(mut player) = level.player(id) {
                player.show_hud();
            }
        }
        Order::Fade(id, data) => {
            if data.times.iter().all(|ticks| *ticks <= MAX_FADE_TICKS)
                && let Some(mut player) = level.player(id)
            {
                let [darken, stay, clear] = data.times.map(u64::from);
                player.fade(Fade::to(data.colour).times(darken, stay, clear));
            }
        }
        Order::Freeze(id) => {
            if let Some(mut player) = level.player(id) {
                player.freeze();
                ledger.traces.frozen.insert(id);
            }
        }
        Order::Unfreeze(id) => {
            ledger.traces.frozen.remove(&id);
            if let Some(mut player) = level.player(id) {
                player.unfreeze();
            }
        }
        Order::ResetFallDistance(id) => {
            if let Some(mut player) = level.player(id) {
                player.reset_fall_distance();
            }
        }
        Order::SetFlying(id, is_flying) => {
            if let Some(mut player) = level.player(id) {
                player.set_flying(is_flying);
            }
        }
        Order::SetAbsorption(id, amount) => {
            if let Some(mut player) = level.player(id) {
                player.set_absorption(amount);
            }
        }
        Order::SetAlwaysShowNameTag(id, always_show) => {
            if let Some(mut player) = level.player(id) {
                player.set_always_show_name_tag(always_show);
            }
        }
        Order::SetSkin(id, pixels, slim) => {
            if !meow_player::Level::is_puppet(id)
                && let Some(mut player) = level.player(id)
                && let Ok(skin) = meow_player::Skin::from_pixels(64, 64, pixels, slim)
            {
                player.set_skin(std::sync::Arc::new(skin));
            }
        }
        Order::AllowFlight(id, is_allowed) => {
            if let Some(mut player) = level.player(id) {
                player.allow_flight(is_allowed);
            }
        }
        Order::SetWalkSpeed(id, speed) => {
            if speed.is_finite()
                && (0.0..=MAX_MOVEMENT_SPEED).contains(&speed)
                && let Some(mut player) = level.player(id)
            {
                player.set_walk_speed(speed);
                ledger.traces.walk_speeds.insert(id, speed);
            }
        }
        Order::SetFlySpeed(id, speed) => {
            if speed.is_finite()
                && (0.0..=MAX_MOVEMENT_SPEED).contains(&speed)
                && let Some(mut player) = level.player(id)
            {
                player.set_fly_speed(speed);
            }
        }
        Order::Lift(id, velocity) => {
            if velocity
                .iter()
                .all(|axis| axis.is_finite() && axis.abs() <= MAX_PUSH)
                && let Some(mut player) = level.player(id)
            {
                player.lift(velocity);
            }
        }
        Order::SetRespawn(id, place) => {
            if is_valid_world_pos(place)
                && let Some(mut player) = level.player(id)
            {
                player.set_respawn(place);
            }
        }
        Order::Transfer(id, address, port) => {
            if !address.is_empty()
                && address.len() <= MAX_ADDRESS_BYTES
                && address.chars().all(|sign| sign.is_ascii_graphic())
                && port != 0
                && let Some(mut player) = level.player(id)
            {
                player.transfer(address, port);
            }
        }
        Order::Kick(id, reason) => {
            if reason.len() <= MAX_TEXT_BYTES
                && let Some(mut player) = level.player(id)
            {
                player.kick(&reason);
            }
        }
        Order::Kill(id) => {
            if let Some(mut player) = level.player(id) {
                player.kill();
            }
        }
        Order::SetNameTag(id, text) => {
            if text.len() <= MAX_SCREEN_TEXT_BYTES
                && let Some(mut player) = level.player(id)
            {
                player.set_name_tag(text.as_str());
                ledger.traces.name_tags.insert(id, text);
            }
        }
        Order::ClearNameTag(id) => {
            if let Some(mut player) = level.player(id) {
                player.clear_name_tag();
                ledger.traces.name_tags.remove(&id);
            }
        }
        Order::SetListName(id, name) => {
            if name.len() <= MAX_SCREEN_TEXT_BYTES
                && let Some(mut player) = level.player(id)
            {
                player.set_list_name(name.as_str());
                ledger.traces.list_names.insert(id, name);
            }
        }
        Order::ClearListName(id) => {
            if let Some(mut player) = level.player(id) {
                player.clear_list_name();
                ledger.traces.list_names.remove(&id);
            }
        }
        Order::HideFrom(target, viewer) => {
            if target != viewer
                && level.player(target).is_some()
                && let Some(mut player) = level.player(viewer)
            {
                player.hide_player(target);
                ledger.traces.hidden_players.insert((viewer, target));
            }
        }
        Order::ShowTo(target, viewer) => {
            ledger.traces.hidden_players.remove(&(viewer, target));
            if let Some(mut player) = level.player(viewer) {
                player.show_player(target);
            }
        }
        Order::SetMaxHealth(id, max) => {
            if max.is_finite()
                && (1.0..=HIGHEST_MAX_HEALTH).contains(&max)
                && let Some(mut player) = level.player(id)
            {
                player.set_max_health(max);
            }
        }
        Order::SetExperience(id, exp_level, progress) => {
            if exp_level <= HIGHEST_LEVEL
                && progress.is_finite()
                && (0.0..=1.0).contains(&progress)
                && let Some(mut player) = level.player(id)
            {
                player.set_experience(Experience {
                    level: exp_level,
                    progress,
                });
            }
        }
        Order::SetBurning(id, is_burning) => {
            if let Some(mut player) = level.player(id) {
                player.set_burning(is_burning);
            }
        }
        Order::Ignite(id, ticks) => {
            if ticks > 0
                && let Some(mut player) = level.player(id)
            {
                player.ignite(u64::from(ticks));
            }
        }
        Order::Extinguish(id) => {
            if let Some(mut player) = level.player(id) {
                player.extinguish();
            }
        }
        Order::RemoveEffect(id, name) => remove_effect(level, ledger, plugin, id, &name),
        Order::SetOffhand(id, item) => set_offhand(level, ledger, plugin, id, item),
        Order::DamageHeld(id, amount) => {
            if (1..=MAX_TOOL_BLOWS).contains(&amount)
                && let Some(mut player) = level.player(id)
            {
                player.damage_held(amount);
            }
        }
        Order::Protect(id, ticks) => {
            if let Some(mut player) = level.player(id) {
                player.protect(u64::from(ticks));
            }
        }
        Order::SendToWorld(id, name) => {
            if !name.is_empty()
                && name.len() <= MAX_NAME_BYTES
                && let Some(mut player) = level.player(id)
            {
                player.send_to(&name);
            }
        }
        Order::PointCompass(id, position) => {
            if is_valid_world_pos(position)
                && let Some(mut player) = level.player(id)
            {
                player.point_compass(position);
            }
        }
        Order::LockInput(id, locks) => {
            if locks.is_empty() || locks.len() > MAX_INPUT_LOCKS {
                return;
            }
            let locks: Vec<InputLock> = locks.into_iter().map(input_lock).collect();
            if let Some(mut player) = level.player(id) {
                player.lock_input(&locks);
                ledger.traces.locked_input.insert(id);
            }
        }
        Order::UnlockInput(id) => {
            ledger.traces.locked_input.remove(&id);
            if let Some(mut player) = level.player(id) {
                player.unlock_input();
            }
        }
        Order::SetTextBelowName(id, text) => {
            if text.len() <= MAX_SCREEN_TEXT_BYTES
                && let Some(mut player) = level.player(id)
            {
                player.set_text_below_name(text.as_str());
                ledger.traces.texts_below.insert(id, text);
            }
        }
        _ => {}
    }
}

fn show_boss_bar(
    level: &mut Control<'_, Shelf>,
    ledger: &mut Ledger,
    id: PlayerId,
    data: BossBarData,
) {
    if data.title.len() > MAX_SCREEN_TEXT_BYTES
        || !data.progress.is_finite()
        || !(0.0..=1.0).contains(&data.progress)
    {
        return;
    }
    let bar = BossBar::new(data.title)
        .progress(data.progress)
        .colour(bar_colour(data.colour))
        .style(bar_style(data.style));
    if let Some(mut player) = level.player(id) {
        player.show_boss_bar(&bar);
        ledger.traces.boss_bars.insert(id, bar);
    }
}

fn remove_effect(
    level: &mut Control<'_, Shelf>,
    ledger: &mut Ledger,
    plugin: &str,
    id: PlayerId,
    name: &str,
) {
    if let Some(effect) = known_effect(ledger, plugin, name)
        && let Some(mut player) = level.player(id)
    {
        player.remove_effect(effect);
    }
}

fn set_offhand(
    level: &mut Control<'_, Shelf>,
    ledger: &mut Ledger,
    plugin: &str,
    id: PlayerId,
    item: Option<ItemData>,
) {
    if level.player(id).is_none() {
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
        player.set_offhand(stack);
    }
}

const fn bar_colour(colour: ContractColour) -> BarColour {
    match colour {
        ContractColour::Pink => BarColour::Pink,
        ContractColour::Blue => BarColour::Blue,
        ContractColour::Red => BarColour::Red,
        ContractColour::Green => BarColour::Green,
        ContractColour::Yellow => BarColour::Yellow,
        ContractColour::Purple => BarColour::Purple,
        ContractColour::RebeccaPurple => BarColour::RebeccaPurple,
        ContractColour::White => BarColour::White,
    }
}

const fn bar_style(style: ContractStyle) -> BarStyle {
    match style {
        ContractStyle::Solid => BarStyle::Solid,
        ContractStyle::SixParts => BarStyle::SixParts,
        ContractStyle::TenParts => BarStyle::TenParts,
        ContractStyle::TwelveParts => BarStyle::TwelveParts,
        ContractStyle::TwentyParts => BarStyle::TwentyParts,
    }
}

pub(crate) const fn shake_kind(kind: ContractShake) -> ShakeKind {
    match kind {
        ContractShake::Positional => ShakeKind::Positional,
        ContractShake::Rotational => ShakeKind::Rotational,
    }
}

const fn input_lock(lock: ContractLock) -> InputLock {
    match lock {
        ContractLock::Camera => InputLock::Camera,
        ContractLock::Movement => InputLock::Movement,
        ContractLock::Walking => InputLock::Walking,
        ContractLock::Sneaking => InputLock::Sneaking,
        ContractLock::Jumping => InputLock::Jumping,
        ContractLock::Mounting => InputLock::Mounting,
        ContractLock::Dismounting => InputLock::Dismounting,
        ContractLock::Forward => InputLock::Forward,
        ContractLock::Backward => InputLock::Backward,
        ContractLock::Left => InputLock::Left,
        ContractLock::Right => InputLock::Right,
    }
}

const fn hud_element(element: ContractHud) -> HudElement {
    match element {
        ContractHud::PaperDoll => HudElement::PaperDoll,
        ContractHud::Armour => HudElement::Armour,
        ContractHud::ToolTips => HudElement::ToolTips,
        ContractHud::TouchControls => HudElement::TouchControls,
        ContractHud::Crosshair => HudElement::Crosshair,
        ContractHud::HotBar => HudElement::HotBar,
        ContractHud::Health => HudElement::Health,
        ContractHud::ExperienceBar => HudElement::ExperienceBar,
        ContractHud::Food => HudElement::Food,
        ContractHud::AirBubbles => HudElement::AirBubbles,
        ContractHud::HorseHealth => HudElement::HorseHealth,
        ContractHud::Effects => HudElement::Effects,
        ContractHud::ItemText => HudElement::ItemText,
    }
}
