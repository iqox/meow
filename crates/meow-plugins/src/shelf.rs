use std::collections::BTreeMap;
use std::ops::ControlFlow;
use std::sync::Arc;

use meow_command::{Access, Call, Command};
use meow_contract::DataAnswer;
use meow_player::{
    ActiveEffect, BlockBreak, BlockPlacement, Caller, ChatLine, Click, Control, Craftwork, Damage,
    DataError, Death, Decision, Effect, GameMode, Impact, ItemStack, Level, MessageFormat, Module,
    Modules, Note, PlayerId, PlayerProfile, PlayerView, Projectile, Reply, Setup, SetupError,
    StackRequest, Terrain, Touch, Zone,
};

use crate::blocks;
use crate::check::NAMESPACE;
use crate::configs::PluginConfigs;
use crate::plugin::{Plugin, PluginError};
use crate::running::RunningPlugin;
use crate::setup;
use crate::worlds;

#[derive(Clone, Default)]
pub struct Plugins {
    list: Arc<[Plugin]>,
    configs: PluginConfigs,
}

impl FromIterator<Plugin> for Plugins {
    fn from_iter<T: IntoIterator<Item = Plugin>>(plugins: T) -> Self {
        Self {
            list: plugins.into_iter().collect(),
            configs: PluginConfigs::default(),
        }
    }
}

impl Plugins {
    #[must_use]
    pub fn with_configs(&self, configs: &PluginConfigs) -> Self {
        let plugins = self.list.iter();
        Self {
            list: plugins
                .map(|plugin| plugin.with_configs(configs.clone()))
                .collect(),
            configs: configs.clone(),
        }
    }

    #[must_use]
    pub fn configs(&self) -> &PluginConfigs {
        &self.configs
    }

    #[must_use]
    pub fn add_to(self, modules: Modules) -> Modules {
        let setup = self.clone();
        modules
            .with(move || Shelf::new(&self))
            .with_setup("plugins", move |target| setup.prepare_in(target))
    }

    pub fn prepare_in(&self, setup: &mut Setup) -> Result<(), SetupError> {
        setup.try_with(|target| setup::prepare_in(&self.list, target))
    }

    pub fn check_reload(&self, next: &Self) -> Result<(), PluginError> {
        setup::check_reload(&self.list, &next.list)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Plugin> {
        self.list.iter()
    }
}

const LIST: &str = "plugins";

pub struct Shelf {
    plugins: Vec<RunningPlugin>,
    item_names: Arc<BTreeMap<i32, String>>,
}

impl Shelf {
    fn list(&self) -> Reply {
        let names: Vec<&str> = self
            .plugins
            .iter()
            .map(|plugin| plugin.code().compiled.name.as_str())
            .collect();
        Reply::done(format!("Plugins ({}): {}", names.len(), names.join(", ")))
    }

    fn new(plugins: &Plugins) -> Self {
        Self {
            plugins: plugins.iter().map(open).collect(),
            item_names: Arc::default(),
        }
    }

    fn change(&mut self, level: &mut Control<'_, Self>) {
        self.replace(level);
        for plugin in &mut self.plugins {
            plugin.learn(level, &self.item_names);
        }
    }

    pub(crate) fn answer_menu(
        &mut self,
        level: &mut Control<'_, Self>,
        name: &str,
        start: u64,
        player: PlayerId,
        menu: u32,
        button: Option<u32>,
    ) {
        if let Some(plugin) = self
            .plugins
            .iter_mut()
            .find(|plugin| plugin.is_instance(name, start))
        {
            plugin.answer_menu(level, player, menu, button);
        }
    }

    pub(crate) fn submit_form(
        &mut self,
        level: &mut Control<'_, Self>,
        (name, start): (&str, u64),
        player: PlayerId,
        menu: u32,
        values: Vec<meow_contract::FormValue>,
    ) {
        if let Some(plugin) = self
            .plugins
            .iter_mut()
            .find(|plugin| plugin.is_instance(name, start))
        {
            plugin.submit_form(level, player, menu, values);
        }
    }

    pub(crate) fn answer_data(
        &mut self,
        level: &mut Control<'_, Self>,
        name: &str,
        start: u64,
        request: u32,
        answer: Result<DataAnswer, DataError>,
    ) {
        if let Some(plugin) = self
            .plugins
            .iter_mut()
            .find(|plugin| plugin.is_instance(name, start))
        {
            plugin.answer_data(level, request, answer);
        }
    }

    pub(crate) fn finish_fill(
        &mut self,
        level: &mut Control<'_, Self>,
        name: &str,
        start: u64,
        zone: Zone,
    ) {
        if let Some(plugin) = self
            .plugins
            .iter_mut()
            .find(|plugin| plugin.is_instance(name, start))
        {
            plugin.finish_fill(level, zone);
        }
    }

    fn replace(&mut self, level: &mut Control<'_, Self>) {
        let Some(plugins) = level.options::<Plugins>() else {
            return;
        };
        let mut old = std::mem::take(&mut self.plugins);
        for plugin in plugins.iter() {
            let is_same = |running: &RunningPlugin| {
                let code = running.code();
                code.compiled.name == plugin.0.compiled.name
                    && code.fingerprint == plugin.0.fingerprint
            };
            let kept = old.iter().position(is_same);
            let running = kept.map_or_else(|| open(plugin), |index| old.swap_remove(index));
            self.plugins.push(running);
        }
        for mut removed in old {
            removed.erase_traces(level);
        }
    }
}

fn short_item_name<'a>(names: &'a BTreeMap<i32, String>, stack: &ItemStack) -> &'a str {
    names
        .get(&stack.network_id)
        .map_or("", |name| name.strip_prefix(NAMESPACE).unwrap_or(name))
}

fn first_refusal(
    plugins: &mut [RunningPlugin],
    ask: impl FnMut(&mut RunningPlugin) -> Decision,
) -> Decision {
    let mut decisions = plugins.iter_mut().map(ask);
    let refusal = decisions.find(|decision| *decision != Decision::Allow);
    refusal.unwrap_or(Decision::Allow)
}

fn open(plugin: &Plugin) -> RunningPlugin {
    RunningPlugin::new(Arc::clone(&plugin.0))
}

impl Module for Shelf {
    type Player = ();

    fn commands(&self) -> Vec<Command> {
        let commands = self
            .plugins
            .iter()
            .flat_map(|plugin| &plugin.code().compiled.commands);
        let mut commands: Vec<Command> = commands.cloned().collect();
        if commands.iter().all(|command| command.name != LIST) {
            commands.push(Command {
                access: Access::Operator,
                overloads: vec![Vec::new()],
                ..Command::new(LIST, "Lists the plugins of the server")
            });
        }
        commands
    }

    fn run(
        &mut self,
        level: &mut Control<'_, Self>,
        caller: Caller,
        call: &Call,
    ) -> Result<Vec<Reply>, Reply> {
        let owns = |plugin: &&mut RunningPlugin| {
            let mut commands = plugin.code().compiled.commands.iter();
            commands.any(|command| command.name == call.command)
        };
        match self.plugins.iter_mut().find(owns) {
            Some(plugin) => plugin.run(level, caller, call),
            None if call.command == LIST => Ok(vec![self.list()]),
            None => Err(Reply::failed("That command is not here any more")),
        }
    }

    fn started(&mut self, level: &mut Control<'_, Self>) {
        let names = level.items().map(|(name, id)| (id, name.to_owned()));
        self.item_names = Arc::new(names.collect());
        self.change(level);
        for plugin in &mut self.plugins {
            plugin.start_if_needed(level);
        }
    }

    fn reloaded(&mut self, level: &mut Control<'_, Self>) {
        self.change(level);
        for plugin in &mut self.plugins {
            plugin.start_if_needed(level);
        }
    }

    fn ticked(&mut self, level: &mut Control<'_, Self>) {
        for plugin in &mut self.plugins {
            plugin.ticked(level);
        }
    }

    fn stopping(&mut self, level: &mut Control<'_, Self>) {
        for plugin in &mut self.plugins {
            plugin.erase_traces(level);
        }
    }

    fn joined(&mut self, level: &mut Control<'_, Self>, player: PlayerId) {
        for plugin in &mut self.plugins {
            plugin.joined(level, player);
        }
    }

    fn left(&mut self, level: &mut Control<'_, Self>, player: PlayerId, profile: &PlayerProfile) {
        for plugin in &mut self.plugins {
            plugin.left(level, player, profile);
        }
    }

    fn moved(&mut self, level: &mut Control<'_, Self>, player: PlayerId, from: [f32; 3]) {
        for plugin in &mut self.plugins {
            plugin.moved(level, player, from);
        }
    }

    fn died(&mut self, level: &mut Control<'_, Self>, player: PlayerId, death: &Death) {
        for plugin in &mut self.plugins {
            plugin.died(level, player, death);
        }
    }

    fn respawned(&mut self, level: &mut Control<'_, Self>, player: PlayerId) {
        for plugin in &mut self.plugins {
            plugin.respawned(level, player);
        }
    }

    fn clicked(&mut self, level: &mut Control<'_, Self>, player: PlayerId, click: Click) {
        if click.is_answered {
            return;
        }
        for plugin in &mut self.plugins {
            plugin.used_item(level, player);
        }
    }

    fn clicked_player(&mut self, level: &mut Control<'_, Self>, player: PlayerId, other: PlayerId) {
        for plugin in &mut self.plugins {
            plugin.clicked_player(level, player, other);
        }
    }

    fn touched(
        &mut self,
        level: &mut Control<'_, Self>,
        player: PlayerId,
        display: u64,
        touch: Touch,
    ) {
        for plugin in &mut self.plugins {
            plugin.touched(level, player, display, touch);
        }
    }

    fn released(
        &mut self,
        level: &mut Control<'_, Self>,
        player: PlayerId,
        stack: &ItemStack,
        ticks: u8,
    ) {
        for plugin in &mut self.plugins {
            plugin.released(level, player, stack, ticks);
        }
    }

    fn consumed(&mut self, level: &mut Control<'_, Self>, player: PlayerId, stack: &ItemStack) {
        for plugin in &mut self.plugins {
            plugin.consumed(level, player, stack);
        }
    }

    fn swung(&mut self, level: &mut Control<'_, Self>, player: PlayerId) {
        for plugin in &mut self.plugins {
            plugin.swung(level, player);
        }
    }

    fn hurt(&mut self, level: &mut Control<'_, Self>, player: PlayerId, damage: &Damage) {
        for plugin in &mut self.plugins {
            plugin.was_hurt(level, player, damage);
        }
    }

    fn projectile_hit(&mut self, level: &mut Control<'_, Self>, impact: &Impact) {
        for plugin in &mut self.plugins {
            plugin.projectile_hit(level, impact);
        }
    }

    fn jumped(&mut self, level: &mut Control<'_, Self>, player: PlayerId) {
        for plugin in &mut self.plugins {
            plugin.jumped(level, player);
        }
    }

    fn landed(&mut self, level: &mut Control<'_, Self>, player: PlayerId, blocks: f32) {
        for plugin in &mut self.plugins {
            plugin.landed(level, player, blocks);
        }
    }

    fn sneaked(&mut self, level: &mut Control<'_, Self>, player: PlayerId, is_sneaking: bool) {
        for plugin in &mut self.plugins {
            plugin.sneaked(level, player, is_sneaking);
        }
    }

    fn held(&mut self, level: &mut Control<'_, Self>, player: PlayerId, slot: u8) {
        for plugin in &mut self.plugins {
            plugin.held(level, player, slot);
        }
    }

    fn broke(&mut self, level: &mut Control<'_, Self>, player: PlayerId, broken: &BlockBreak) {
        for plugin in &mut self.plugins {
            plugin.broke(level, player, broken);
        }
    }

    fn placed(&mut self, level: &mut Control<'_, Self>, player: PlayerId, placed: &BlockPlacement) {
        for plugin in &mut self.plugins {
            plugin.placed(level, player, placed);
        }
    }

    fn picked_up(&mut self, level: &mut Control<'_, Self>, player: PlayerId, stack: &ItemStack) {
        for plugin in &mut self.plugins {
            plugin.picked_up(level, player, stack);
        }
    }

    fn crafted(&mut self, level: &mut Control<'_, Self>, player: PlayerId, work: &Craftwork) {
        for plugin in &mut self.plugins {
            plugin.crafted(level, player, work);
        }
    }

    fn camera_returned(&mut self, level: &mut Control<'_, Shelf>, player: PlayerId) {
        for plugin in &mut self.plugins {
            plugin.camera_returned(level, player);
        }
    }

    fn sprinted(&mut self, level: &mut Control<'_, Self>, player: PlayerId, is_sprinting: bool) {
        for plugin in &mut self.plugins {
            plugin.sprinted(level, player, is_sprinting);
        }
    }

    fn swam(&mut self, level: &mut Control<'_, Self>, player: PlayerId, is_swimming: bool) {
        for plugin in &mut self.plugins {
            plugin.swam(level, player, is_swimming);
        }
    }

    fn glided(&mut self, level: &mut Control<'_, Self>, player: PlayerId, is_gliding: bool) {
        for plugin in &mut self.plugins {
            plugin.glided(level, player, is_gliding);
        }
    }

    fn flew(&mut self, level: &mut Control<'_, Self>, player: PlayerId, is_flying: bool) {
        for plugin in &mut self.plugins {
            plugin.flew(level, player, is_flying);
        }
    }

    fn changed_mode(&mut self, level: &mut Control<'_, Self>, player: PlayerId, mode: GameMode) {
        for plugin in &mut self.plugins {
            plugin.changed_mode(level, player, mode);
        }
    }

    fn opened(&mut self, level: &mut Control<'_, Shelf>, player: PlayerId, position: [i32; 3]) {
        if !self
            .plugins
            .iter()
            .any(|plugin| plugin.hears("open_container"))
        {
            return;
        }
        let block = blocks::block_at(&level.terrain(), position, vec![position]);
        for plugin in &mut self.plugins {
            plugin.opened(level, player, block.clone());
        }
    }

    fn closed(&mut self, level: &mut Control<'_, Shelf>, player: PlayerId, position: [i32; 3]) {
        if !self
            .plugins
            .iter()
            .any(|plugin| plugin.hears("close_container"))
        {
            return;
        }
        let block = blocks::block_at(&level.terrain(), position, vec![position]);
        for plugin in &mut self.plugins {
            plugin.closed(level, player, block.clone());
        }
    }

    fn wrote_sign(&mut self, level: &mut Control<'_, Shelf>, player: PlayerId, position: [i32; 3]) {
        if !self.plugins.iter().any(|plugin| plugin.hears("wrote_sign")) {
            return;
        }
        let block = blocks::block_at(&level.terrain(), position, vec![position]);
        for plugin in &mut self.plugins {
            plugin.wrote_sign(level, player, block.clone());
        }
    }

    fn copy_failed(&mut self, level: &mut Control<'_, Shelf>, copy: &str, reason: &str) {
        if !self
            .plugins
            .iter()
            .any(|plugin| plugin.hears("copy_failed"))
        {
            return;
        }
        for plugin in &mut self.plugins {
            if plugin.take_asked_copy(copy) {
                plugin.copy_failed(level, copy, reason);
            }
        }
    }

    fn heard(&mut self, level: &mut Control<'_, Shelf>, note: &Note) {
        if !self.plugins.iter().any(|plugin| plugin.hears("told")) {
            return;
        }
        worlds::hear(&mut self.plugins, level, note);
    }

    fn may_say(&mut self, player: &mut PlayerView<'_, ()>, line: &mut ChatLine) -> Decision {
        first_refusal(&mut self.plugins, |plugin| plugin.may_say(player, line))
    }

    fn format_message(
        &mut self,
        level: &Level,
        message: MessageFormat<'_>,
    ) -> ControlFlow<Option<String>> {
        for plugin in &mut self.plugins {
            plugin.format_message(level, message)?;
        }
        ControlFlow::Continue(())
    }

    fn may_break(
        &mut self,
        player: &mut PlayerView<'_, ()>,
        terrain: &Terrain<'_>,
        broken: &mut BlockBreak,
    ) -> Decision {
        first_refusal(&mut self.plugins, |plugin| {
            plugin.may_break(player, terrain, broken)
        })
    }

    fn may_place(
        &mut self,
        player: &mut PlayerView<'_, ()>,
        terrain: &Terrain<'_>,
        placed: &BlockPlacement,
    ) -> Decision {
        first_refusal(&mut self.plugins, |plugin| {
            plugin.may_place(player, terrain, placed)
        })
    }

    fn may_click(
        &mut self,
        player: &mut PlayerView<'_, ()>,
        terrain: &Terrain<'_>,
        position: [i32; 3],
    ) -> Decision {
        first_refusal(&mut self.plugins, |plugin| {
            plugin.may_click(player, terrain, position)
        })
    }

    fn may_run(&mut self, player: &mut PlayerView<'_, ()>, line: &str) -> Decision {
        first_refusal(&mut self.plugins, |plugin| plugin.may_run(player, line))
    }

    fn may_throw(&mut self, player: &mut PlayerView<'_, ()>, projectile: &Projectile) -> Decision {
        first_refusal(&mut self.plugins, |plugin| {
            plugin.may_throw(player, projectile.kind())
        })
    }

    fn may_blast(&mut self, terrain: &Terrain<'_>, position: [f32; 3], power: f32) -> Decision {
        first_refusal(&mut self.plugins, |plugin| {
            plugin.may_blast(terrain, position, power)
        })
    }

    fn slept(&mut self, level: &mut Control<'_, Self>, player: PlayerId, bed: [i32; 3]) {
        if !self.plugins.iter().any(|plugin| plugin.hears("sleep")) {
            return;
        }
        let block = blocks::block_at(&level.terrain(), bed, vec![bed]);
        for plugin in &mut self.plugins {
            plugin.slept(level, player, block.clone());
        }
    }

    fn woke(&mut self, level: &mut Control<'_, Self>, player: PlayerId) {
        for plugin in &mut self.plugins {
            plugin.woke(level, player);
        }
    }

    fn affected(&mut self, level: &mut Control<'_, Self>, player: PlayerId, active: ActiveEffect) {
        for plugin in &mut self.plugins {
            plugin.affected(level, player, active);
        }
    }

    fn recovered(&mut self, level: &mut Control<'_, Self>, player: PlayerId, effect: Effect) {
        for plugin in &mut self.plugins {
            plugin.recovered(level, player, effect);
        }
    }

    fn healed(&mut self, level: &mut Control<'_, Self>, player: PlayerId, amount: f32) {
        for plugin in &mut self.plugins {
            plugin.healed(level, player, amount);
        }
    }

    fn levelled(&mut self, level: &mut Control<'_, Self>, player: PlayerId, before: u16, now: u16) {
        for plugin in &mut self.plugins {
            plugin.levelled(level, player, before, now);
        }
    }

    fn may_teleport(&mut self, player: &mut PlayerView<'_, ()>, position: [f32; 3]) -> Decision {
        first_refusal(&mut self.plugins, |plugin| {
            plugin.may_teleport(player, position)
        })
    }

    fn may_drop(&mut self, player: &mut PlayerView<'_, ()>, stack: &ItemStack) -> Decision {
        let item = short_item_name(&self.item_names, stack);
        first_refusal(&mut self.plugins, |plugin| plugin.may_drop(player, item))
    }

    fn may_pick_up(&mut self, player: &mut PlayerView<'_, ()>, stack: &ItemStack) -> Decision {
        if !self
            .plugins
            .iter()
            .any(|plugin| plugin.hears("pick_up_item"))
        {
            return Decision::Allow;
        }
        let item = short_item_name(&self.item_names, stack);
        first_refusal(&mut self.plugins, |plugin| plugin.may_pick_up(player, item))
    }

    fn may_move_items(&mut self, player: &mut PlayerView<'_, ()>, _: &StackRequest) -> Decision {
        first_refusal(&mut self.plugins, |plugin| plugin.may_move_items(player))
    }

    fn may_hurt(
        &mut self,
        victim: &mut PlayerView<'_, ()>,
        attacker: Option<&mut PlayerView<'_, ()>>,
        damage: &mut Damage,
    ) -> Decision {
        let attacker = attacker.as_deref();
        first_refusal(&mut self.plugins, |plugin| {
            plugin.may_hurt(victim, attacker, damage)
        })
    }

    fn may_die(&mut self, player: &mut PlayerView<'_, ()>, death: &mut Death) -> Decision {
        first_refusal(&mut self.plugins, |plugin| plugin.may_die(player, death))
    }
}
