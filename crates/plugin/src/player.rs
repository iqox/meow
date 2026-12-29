use xo_contract::{Order, PlayerNumber, Question, Reply};

use crate::bot::Steering;
use crate::camera::Scene;
use crate::chest_menu::{self, ChestMenu};
use crate::combat::{Armour, Effect, Projectile};
use crate::item::{Item, SlotItem};
use crate::menu::{self, Menu};
use crate::screen::{
    BossBar, Fade, HudElement, InputLock, MAX_HUD_ELEMENTS, MAX_INPUT_LOCKS, ShakeKind,
};
use crate::show::{GameMode, MAX_SIDEBAR_LINES, Title};
use crate::wire::{ask, order};
use crate::world::{Block, Position};

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Player(pub(crate) PlayerNumber);

#[derive(Clone, Debug, PartialEq)]
pub struct Aim {
    pub player: Option<Player>,
    pub block: Option<Block>,
    pub distance: f32,
}

#[must_use]
pub fn players() -> Vec<Player> {
    match ask(Question::Players) {
        Reply::Players(players) => players.into_iter().map(Player).collect(),
        _ => Vec::new(),
    }
}

impl Player {
    pub fn message(self, text: impl Into<String>) {
        order(Order::Message(self.0, text.into()));
    }

    pub fn title(self, text: impl Into<String>) {
        self.show_title(&Title::new(text));
    }

    pub fn show_title(self, title: &Title) {
        order(Order::Title(self.0, title.wire()));
    }

    pub fn action_bar(self, text: impl Into<String>) {
        order(Order::ActionBar(self.0, text.into()));
    }

    pub fn sidebar<T: AsRef<str>>(
        self,
        title: impl Into<String>,
        lines: impl IntoIterator<Item = T>,
    ) {
        let lines = lines
            .into_iter()
            .take(MAX_SIDEBAR_LINES)
            .map(|line| line.as_ref().to_owned())
            .collect();
        order(Order::Sidebar(self.0, title.into(), lines));
    }

    pub fn hide_sidebar(self) {
        order(Order::HideSidebar(self.0));
    }

    pub fn show_form(
        self,
        form: crate::Form,
        submit: impl FnOnce(Self, Vec<crate::FormValue>) + 'static,
    ) {
        crate::menu::show_form(self, form, Box::new(submit));
    }

    pub fn set_fog(self, fog: &[&str]) {
        order(Order::SetFog(
            self.0,
            fog.iter().map(|name| (*name).to_owned()).collect(),
        ));
    }

    pub fn close_forms(self) {
        order(Order::CloseForms(self.0));
    }

    pub fn show_menu(self, menu: Menu) {
        menu::show(self, menu);
    }

    pub fn show_chest(self, menu: ChestMenu) {
        chest_menu::show(self, menu);
    }

    pub fn close_chest(self) {
        order(Order::CloseChest(self.0));
    }

    pub fn sound(self, name: impl Into<String>) {
        order(Order::Sound(self.0, name.into()));
    }

    pub fn set_game_mode(self, mode: GameMode) {
        order(Order::SetGameMode(self.0, mode.into()));
    }

    #[must_use]
    pub fn game_mode(self) -> Option<GameMode> {
        match ask(Question::GameMode(self.0)) {
            Reply::GameMode(mode) => Some(mode.into()),
            _ => None,
        }
    }

    pub fn keep_state(self) {
        order(Order::KeepState(self.0));
    }

    pub fn restore_state(self) {
        order(Order::RestoreState(self.0));
    }

    pub fn heal(self, amount: impl Into<f64>) {
        order(Order::Heal(self.0, amount.into() as f32));
    }

    pub fn teleport(self, place: impl Into<Position>) {
        let Position { x, y, z } = place.into();
        order(Order::Teleport(self.0, [x, y, z]));
    }

    pub fn teleport_facing(self, position: impl Into<Position>, pitch: f32, yaw: f32) {
        let Position { x, y, z } = position.into();
        order(Order::TeleportFacing(self.0, [x, y, z], [pitch, yaw]));
    }

    pub fn give(self, item: impl Into<Item>) {
        order(Order::Give(self.0, item.into().0));
    }

    pub fn set_item(self, slot: u8, item: impl SlotItem) {
        order(Order::SetItem(self.0, slot, item.into_slot()));
    }

    pub fn hold(self, slot: u8) {
        order(Order::Hold(self.0, slot));
    }

    pub fn clear_items(self) {
        order(Order::ClearItems(self.0));
    }

    #[must_use]
    pub fn held_item(self) -> Option<Item> {
        match ask(Question::HeldItem(self.0)) {
            Reply::Item(item) => Some(Item(item)),
            _ => None,
        }
    }

    #[must_use]
    pub fn name(self) -> String {
        match ask(Question::Name(self.0)) {
            Reply::Text(name) => name,
            _ => String::new(),
        }
    }

    #[must_use]
    pub fn account_id(self) -> Option<String> {
        match ask(Question::AccountId(self.0)) {
            Reply::Text(id) => Some(id),
            _ => None,
        }
    }

    #[must_use]
    pub fn device_platform(self) -> Option<String> {
        match ask(Question::DevicePlatform(self.0)) {
            Reply::Text(platform) => Some(platform),
            _ => None,
        }
    }

    #[must_use]
    pub fn input_mode(self) -> Option<String> {
        match ask(Question::InputMode(self.0)) {
            Reply::Text(mode) => Some(mode),
            _ => None,
        }
    }

    #[must_use]
    pub fn locale(self) -> Option<String> {
        match ask(Question::Locale(self.0)) {
            Reply::Text(locale) => Some(locale),
            _ => None,
        }
    }

    #[must_use]
    pub fn is_here(self) -> bool {
        self.position().is_some()
    }

    #[must_use]
    pub fn position(self) -> Option<Position> {
        match ask(Question::Position(self.0)) {
            Reply::Position(place) => Some(place.into()),
            _ => None,
        }
    }

    #[must_use]
    pub fn health(self) -> f32 {
        match ask(Question::Health(self.0)) {
            Reply::Number(health) => health,
            _ => 0.0,
        }
    }

    pub fn set_armour(self, piece: Armour, item: impl SlotItem) {
        order(Order::SetArmour(self.0, piece as u8, item.into_slot()));
    }

    pub fn add_effect(self, effect: Effect, level: u8, ticks: u32, has_particles: bool) {
        let name = effect.name().to_owned();
        order(if has_particles {
            Order::AddEffect(self.0, name, level, ticks)
        } else {
            Order::AddEffectWithoutParticles(self.0, name, level, ticks)
        });
    }

    #[must_use]
    pub fn has_effect(self, effect: Effect) -> bool {
        matches!(
            ask(Question::HasEffect(self.0, effect.name().to_owned())),
            Reply::Bool(true)
        )
    }

    pub fn set_absorption(self, amount: impl Into<f64>) {
        order(Order::SetAbsorption(self.0, amount.into() as f32));
    }

    pub fn clear_effects(self) {
        order(Order::ClearEffects(self.0));
    }

    pub fn set_food(self, food: u8) {
        order(Order::SetFood(self.0, food));
    }

    pub fn push(self, velocity: [f32; 3]) {
        order(Order::Push(self.0, velocity));
    }

    pub fn hurt(self, amount: impl Into<f64>) {
        order(Order::Hurt(self.0, amount.into() as f32));
    }

    pub fn take_item(self, item: impl Into<String>, count: u32) -> bool {
        matches!(
            ask(Question::TakeItem(self.0, item.into(), count)),
            Reply::Bool(true)
        )
    }

    #[must_use]
    pub fn count_item(self, item: impl Into<String>) -> u32 {
        match ask(Question::CountItem(self.0, item.into())) {
            Reply::Count(count) => count,
            _ => 0,
        }
    }

    pub fn cool_down(self, item: impl Into<String>, ticks: u32) {
        order(Order::CoolDown(self.0, item.into(), ticks));
    }

    #[must_use]
    pub fn is_cooling_down(self, item: impl Into<String>) -> bool {
        matches!(
            ask(Question::IsCoolingDown(self.0, item.into())),
            Reply::Bool(true)
        )
    }

    pub fn throw(self, projectile: Projectile, speed: impl Into<f64>) {
        order(Order::Throw(self.0, projectile.wire(), speed.into() as f32));
    }

    pub fn set_score(self, score: i32) {
        order(Order::SetScore(self.0, score));
    }

    #[must_use]
    pub fn look_direction(self) -> Option<[f32; 3]> {
        match ask(Question::LookDirection(self.0)) {
            Reply::Direction(direction) => Some(direction),
            _ => None,
        }
    }

    pub fn steer(self, steering: Steering) {
        order(Order::Steer(self.0, steering));
    }

    pub fn swing(self) {
        order(Order::Swing(self.0));
    }

    pub fn remove_bot(self) {
        order(Order::RemoveBot(self.0));
    }

    #[must_use]
    pub fn is_bot(self) -> bool {
        matches!(ask(Question::IsBot(self.0)), Reply::Bool(true))
    }

    #[must_use]
    pub fn rotation(self) -> Option<[f32; 2]> {
        match ask(Question::Rotation(self.0)) {
            Reply::Rotation(rotation) => Some(rotation),
            _ => None,
        }
    }

    pub fn set_natural_regeneration(self, enabled: bool) {
        order(Order::SetNaturalRegeneration(self.0, enabled));
    }

    pub fn pause_hunger(self, is_paused: bool) {
        order(Order::PauseHunger(self.0, is_paused));
    }

    pub fn show_boss_bar(self, bar: &BossBar) {
        order(Order::ShowBossBar(self.0, bar.wire()));
    }

    pub fn hide_boss_bar(self) {
        order(Order::HideBossBar(self.0));
    }

    pub fn show_toast(self, title: impl Into<String>, text: impl Into<String>) {
        order(Order::ShowToast(self.0, title.into(), text.into()));
    }

    pub fn show_popup(self, text: impl Into<String>) {
        order(Order::ShowPopup(self.0, text.into()));
    }

    pub fn show_tip(self, text: impl Into<String>) {
        order(Order::ShowTip(self.0, text.into()));
    }

    pub fn clear_title(self) {
        order(Order::ClearTitle(self.0));
    }

    pub fn stop_sound(self, name: impl Into<String>) {
        order(Order::StopSound(self.0, name.into()));
    }

    pub fn stop_all_sounds(self) {
        order(Order::StopAllSounds(self.0));
    }

    pub fn shake_camera(self, kind: ShakeKind, intensity: impl Into<f64>, ticks: u32) {
        order(Order::ShakeCamera(
            self.0,
            kind,
            intensity.into() as f32,
            ticks,
        ));
    }

    pub fn hide_hud(self, elements: &[HudElement]) {
        let elements = elements
            .iter()
            .copied()
            .take(MAX_HUD_ELEMENTS + 1)
            .collect();
        order(Order::HideHud(self.0, elements));
    }

    pub fn show_hud(self) {
        order(Order::ShowHud(self.0));
    }

    pub fn fade(self, fade: Fade) {
        order(Order::Fade(self.0, fade.wire()));
    }

    pub fn freeze(self) {
        order(Order::Freeze(self.0));
    }

    pub fn unfreeze(self) {
        order(Order::Unfreeze(self.0));
    }

    #[must_use]
    pub fn is_sneaking(self) -> bool {
        matches!(ask(Question::IsSneaking(self.0)), Reply::Bool(true))
    }

    #[must_use]
    pub fn is_flying(self) -> bool {
        matches!(ask(Question::IsFlying(self.0)), Reply::Bool(true))
    }

    pub fn set_flying(self, is_flying: bool) {
        order(Order::SetFlying(self.0, is_flying));
    }

    pub fn reset_fall_distance(self) {
        order(Order::ResetFallDistance(self.0));
    }

    pub fn allow_flight(self, is_allowed: bool) {
        order(Order::AllowFlight(self.0, is_allowed));
    }

    pub fn set_walk_speed(self, speed: impl Into<f64>) {
        order(Order::SetWalkSpeed(self.0, speed.into() as f32));
    }

    pub fn set_fly_speed(self, speed: impl Into<f64>) {
        order(Order::SetFlySpeed(self.0, speed.into() as f32));
    }

    pub fn lift(self, velocity: [f32; 3]) {
        order(Order::Lift(self.0, velocity));
    }

    pub fn set_respawn(self, place: impl Into<Position>) {
        let Position { x, y, z } = place.into();
        order(Order::SetRespawn(self.0, [x, y, z]));
    }

    pub fn transfer(self, address: impl Into<String>, port: u16) {
        order(Order::Transfer(self.0, address.into(), port));
    }

    pub fn kick(self, reason: impl Into<String>) {
        order(Order::Kick(self.0, reason.into()));
    }

    pub fn kill(self) {
        order(Order::Kill(self.0));
    }

    pub fn set_name_tag(self, text: impl Into<String>) {
        order(Order::SetNameTag(self.0, text.into()));
    }

    pub fn set_always_show_name_tag(self, always_show: bool) {
        order(Order::SetAlwaysShowNameTag(self.0, always_show));
    }

    pub fn set_skin(self, pixels: &[u8], slim_arms: bool) {
        if pixels.len() == 64 * 64 * 4 {
            order(Order::SetSkin(self.0, pixels.to_vec(), slim_arms));
        }
    }

    pub fn clear_name_tag(self) {
        order(Order::ClearNameTag(self.0));
    }

    pub fn set_list_name(self, name: impl Into<String>) {
        order(Order::SetListName(self.0, name.into()));
    }

    pub fn clear_list_name(self) {
        order(Order::ClearListName(self.0));
    }

    pub fn hide_from(self, other: Self) {
        order(Order::HideFrom(self.0, other.0));
    }

    pub fn show_to(self, other: Self) {
        order(Order::ShowTo(self.0, other.0));
    }

    pub fn set_max_health(self, max: impl Into<f64>) {
        order(Order::SetMaxHealth(self.0, max.into() as f32));
    }

    pub fn set_experience(self, level: u16, progress: impl Into<f64>) {
        order(Order::SetExperience(self.0, level, progress.into() as f32));
    }

    pub fn set_burning(self, is_burning: bool) {
        order(Order::SetBurning(self.0, is_burning));
    }

    pub fn ignite(self, ticks: u32) {
        order(Order::Ignite(self.0, ticks));
    }

    pub fn extinguish(self) {
        order(Order::Extinguish(self.0));
    }

    pub fn remove_effect(self, effect: Effect) {
        order(Order::RemoveEffect(self.0, effect.name().to_owned()));
    }

    pub fn set_offhand(self, item: impl SlotItem) {
        order(Order::SetOffhand(self.0, item.into_slot()));
    }

    pub fn damage_held(self, amount: u32) {
        order(Order::DamageHeld(self.0, amount));
    }

    pub fn protect(self, ticks: u32) {
        order(Order::Protect(self.0, ticks));
    }

    pub fn send_to_world(self, name: impl Into<String>) {
        order(Order::SendToWorld(self.0, name.into()));
    }

    pub fn play_scene(self, scene: Scene) {
        order(Order::PlayScene(self.0, scene.wire()));
    }

    pub fn release_camera(self) {
        order(Order::ReleaseCamera(self.0));
    }

    pub fn point_compass(self, position: impl Into<Position>) {
        let Position { x, y, z } = position.into();
        order(Order::PointCompass(self.0, [x, y, z]));
    }

    pub fn lock_input(self, locks: &[InputLock]) {
        let locks = locks.iter().copied().take(MAX_INPUT_LOCKS + 1).collect();
        order(Order::LockInput(self.0, locks));
    }

    pub fn unlock_input(self) {
        order(Order::UnlockInput(self.0));
    }

    pub fn set_text_below_name(self, text: impl Into<String>) {
        order(Order::SetTextBelowName(self.0, text.into()));
    }

    #[must_use]
    pub fn aims_at(self, blocks: impl Into<f64>) -> Option<Aim> {
        match ask(Question::AimsAt(self.0, blocks.into() as f32)) {
            Reply::Aim(aim) => Some(Aim {
                player: aim.player.map(Player),
                block: aim.block.map(Block),
                distance: aim.distance,
            }),
            _ => None,
        }
    }

    #[must_use]
    pub fn is_operator(self) -> bool {
        matches!(ask(Question::IsOperator(self.0)), Reply::Bool(true))
    }
}
