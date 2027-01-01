use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, LazyLock};

use meow_command::CommandSetError;
use meow_config::{ConfigError, WorldName};
use meow_player::{
    AccountKey, Caller, DataAnswer, DataRequest, Dispatch, Ledger, Level, LevelEvent,
    LevelSettings, LoadedPlayer, MemoryLedger, Modules, OptionPlans, Order, PlaySession, PlayerId,
    PlayerProfile, PlayerRecord, RecipeBook, Report, ServerRequest, Setup, SetupError,
    UnsavedPlayer, answer_requests, vanilla_commands,
};
use meow_protocol::{
    Disconnect, GameMode, GamePacket, PackResponse, RequestChunkRadius, ResourcePackClientResponse,
    SetLocalPlayerAsInitialised, Skin, SpawnCatalog,
};
use meow_vanilla::VanillaError;
use meow_world::{BlockUpgrades, Column, MIN_Y, UnsavedColumn, UpgradeError, World};
use thiserror::Error;

pub const SPAWN: [f32; 3] = [0.5, 64.0, 0.5];
pub const GROUND: i32 = 63;

const CHUNK_RADIUS: i32 = 4;
const MAX_PLAYERS: usize = 100;
const MAX_ROUNDS: usize = 64;
const NOON: i64 = 6_000;
const AIR: &str = "minecraft:air";
const STONE: &str = "minecraft:stone";

static CATALOG: LazyLock<Result<SpawnCatalog, VanillaError>> = LazyLock::new(meow_vanilla::load);
static UPGRADES: LazyLock<Result<Arc<BlockUpgrades>, UpgradeError>> =
    LazyLock::new(|| BlockUpgrades::decode(meow_vanilla::BLOCK_UPGRADES_NBT).map(Arc::new));

#[derive(Debug, Error)]
pub enum TestError {
    #[error("the game data cannot be read: {0}")]
    Catalog(&'static VanillaError),
    #[error("the block upgrades cannot be read: {0}")]
    Upgrades(&'static UpgradeError),
    #[error(transparent)]
    WorldName(#[from] ConfigError),
    #[error("the game commands are not valid: {0}")]
    Commands(#[from] CommandSetError),
    #[error("the default world already has another game mode")]
    DefaultGameMode,
    #[error(transparent)]
    Setup(#[from] SetupError),
}

pub fn catalog() -> Result<&'static SpawnCatalog, TestError> {
    CATALOG.as_ref().map_err(TestError::Catalog)
}

type Events = Vec<(PlayerId, LevelEvent)>;
type Columns = BTreeMap<[i32; 2], Column>;

pub struct TestServer {
    pub(crate) level: Level,
    catalog: SpawnCatalog,
    game_mode: GameMode,
    pub(crate) input_tick: u64,
    pub(crate) last_request: i32,
    pub(crate) sent: BTreeMap<PlayerId, Vec<GamePacket>>,
    kicked: BTreeMap<PlayerId, Disconnect>,
    last_id: PlayerId,
    worlds: BTreeMap<WorldName, Level>,
    here: BTreeSet<PlayerId>,
    stored: BTreeMap<AccountKey, PlayerRecord>,
    asked: Vec<(WorldName, bool)>,
    requests: Vec<(Caller, ServerRequest)>,
    templates: BTreeMap<WorldName, (GameMode, Modules)>,
    disk: BTreeMap<WorldName, Columns>,
    copying: Vec<WorldName>,
    ending: Vec<WorldName>,
    ledger: Box<dyn Ledger>,
    ticks: u64,
    option_plans: OptionPlans,
}

impl TestServer {
    pub fn new(game_mode: GameMode) -> Result<Self, TestError> {
        Self::with_world(game_mode, flat_world(catalog()?))
    }

    pub fn with_world(game_mode: GameMode, world: World) -> Result<Self, TestError> {
        Self::with_catalog(game_mode, world, catalog()?.clone())
    }

    pub fn with_modules(game_mode: GameMode, modules: &Modules) -> Result<Self, TestError> {
        let mut catalog = catalog()?.clone();
        let mut setup = modules.prepare()?;
        setup.complete(&mut catalog)?;
        setup.apply_packs(&mut catalog)?;
        let mut server = Self::with_catalog(game_mode, flat_world(&catalog), catalog)?;
        server.open(setup)?;
        modules.install_in(&mut server.level)?;
        Ok(server)
    }

    fn with_catalog(
        game_mode: GameMode,
        world: World,
        catalog: SpawnCatalog,
    ) -> Result<Self, TestError> {
        let level = level_of(world, &catalog, game_mode, NOON, SPAWN)?;
        Ok(Self {
            level,
            catalog,
            game_mode,
            input_tick: 0,
            last_request: 1,
            sent: BTreeMap::new(),
            kicked: BTreeMap::new(),
            last_id: 0,
            worlds: BTreeMap::new(),
            here: BTreeSet::new(),
            stored: BTreeMap::new(),
            asked: Vec::new(),
            requests: Vec::new(),
            templates: BTreeMap::new(),
            disk: BTreeMap::new(),
            copying: Vec::new(),
            ending: Vec::new(),
            ledger: Box::new(MemoryLedger::new()),
            ticks: 0,
            option_plans: OptionPlans::default(),
        })
    }

    pub fn prepare(&mut self, modules: &Modules) -> Result<(), SetupError> {
        self.open(modules.prepare()?)
    }

    fn open(&mut self, mut setup: Setup) -> Result<(), SetupError> {
        let recipes = Arc::new(RecipeBook::new(setup.take_recipes(), &self.catalog)?);
        self.level.teach(Arc::clone(&recipes));
        for level in self.worlds.values_mut() {
            level.teach(Arc::clone(&recipes));
        }
        for level in self.worlds.values_mut() {
            self.level.introduce(level);
        }
        self.option_plans = setup.take_options();
        let options = self.option_plans.read()?;
        self.level.share_options(options.clone());
        for level in self.worlds.values_mut() {
            level.share_options(options.clone());
        }
        Ok(())
    }

    pub fn reload_options(&mut self) -> Result<(), SetupError> {
        let options = self.option_plans.read()?;
        self.change(|level, out| level.change_options(options.clone(), out));
        let names: Vec<WorldName> = self.worlds.keys().cloned().collect();
        for name in &names {
            self.change_in(Some(name), |level, out| {
                level.change_options(options.clone(), out);
            });
        }
        Ok(())
    }

    pub fn keep_data_in(&mut self, ledger: impl Ledger) {
        self.ledger = Box::new(ledger);
    }

    pub fn ledger(&mut self) -> &mut dyn Ledger {
        self.ledger.as_mut()
    }

    pub fn add_world(&mut self, name: &str, game_mode: GameMode) -> Result<(), TestError> {
        self.add_world_with(name, game_mode, |_| Ok(()))
    }

    pub fn add_world_with(
        &mut self,
        name: &str,
        game_mode: GameMode,
        prepare: impl FnOnce(&mut Level) -> Result<(), CommandSetError>,
    ) -> Result<(), TestError> {
        let name = WorldName::parse(name)?;
        let world = flat_world(&self.catalog);
        let level = level_of(world, &self.catalog, game_mode, NOON, SPAWN)?;
        let mut level = level.named(name.clone());
        level.teach(Arc::clone(self.level.recipes()));
        level.share_options(self.level.options().clone());
        prepare(&mut level)?;
        self.level.introduce(&mut level);
        self.worlds.insert(name.clone(), level);
        self.change(|level, out| level.add_world(name, out));
        Ok(())
    }

    pub fn add_template(
        &mut self,
        name: &str,
        game_mode: GameMode,
        modules: Modules,
    ) -> Result<(), TestError> {
        let known = WorldName::parse(name)?;
        if !known.is_default() {
            self.add_world_with(name, game_mode, |level| modules.install_in(level))?;
        } else if game_mode == self.game_mode {
            modules.install_in(&mut self.level)?;
        } else {
            return Err(TestError::DefaultGameMode);
        }
        self.templates.insert(known, (game_mode, modules));
        Ok(())
    }

    fn open_copy(&mut self, copy: WorldName) {
        let opened = self.copy_level(&copy);
        match opened {
            Ok(level) => {
                self.worlds.insert(copy.clone(), level);
                self.change_in(Some(&copy), |level, out| level.start(out));
                self.change(|level, out| level.add_world(copy, out));
            }
            Err(reason) => self.change(|level, out| level.refuse_world(&copy, &reason, out)),
        }
    }

    fn copy_level(&mut self, copy: &WorldName) -> Result<Level, String> {
        let template = copy.template().unwrap_or_else(WorldName::default_world);
        let world = (!template.is_default()).then_some(&template);
        self.save_world(world);
        let original = world.map_or(Some(&self.level), |name| self.worlds.get(name));
        let original = original.ok_or("the world it copies is not open")?;
        let (time, spawn) = (original.time(), original.spawn());
        let (game_mode, modules) = self
            .templates
            .get(&template)
            .ok_or("use `add_template` for the worlds that are copied")?;
        let world = World::new(
            original.world().air(),
            original.world().seed(),
            Arc::clone(original.world().generator()),
        );
        let level = level_of(world, &self.catalog, *game_mode, time, spawn)
            .map_err(|error| error.to_string())?;
        let mut level = level.named(copy.clone());
        level.teach(Arc::clone(self.level.recipes()));
        level.share_options(self.level.options().clone());
        let installed = modules.install_in(&mut level);
        installed.map_err(|error| error.to_string())?;
        self.level.introduce(&mut level);
        let columns = self.disk.get(&template).cloned().unwrap_or_default();
        self.disk.insert(copy.clone(), columns);
        Ok(level)
    }

    #[must_use]
    pub fn world(&self, name: &str) -> Option<&Level> {
        let mut worlds = self.worlds.iter();
        let found = worlds.find(|(known, _)| known.as_str() == name);
        found.map(|(_, level)| level)
    }

    pub fn close_world(&mut self, name: &str) {
        let mut known = self.worlds.keys();
        if let Some(name) = known.find(|known| known.as_str() == name).cloned() {
            self.end_world(&name);
        }
    }

    fn end_world(&mut self, name: &WorldName) {
        self.worlds.remove(name);
        if name.is_copy() {
            self.disk.remove(name);
        }
        self.change(|level, out| level.forget_world(name, out));
    }

    pub fn asked_worlds(&mut self) -> Vec<(WorldName, bool)> {
        std::mem::take(&mut self.asked)
    }

    pub fn asked_of_server(&mut self) -> Vec<(Caller, ServerRequest)> {
        std::mem::take(&mut self.requests)
    }

    #[must_use]
    pub fn whereabouts(&self, id: PlayerId) -> Option<&str> {
        self.level.whereabouts(id).map(WorldName::as_str)
    }

    pub(crate) fn level_of(&self, id: PlayerId) -> &Level {
        let world = self.level.whereabouts(id);
        let world = world.and_then(|world| self.worlds.get(world));
        world.unwrap_or(&self.level)
    }

    #[must_use]
    pub fn level(&self) -> &Level {
        &self.level
    }

    pub fn level_mut(&mut self) -> &mut Level {
        &mut self.level
    }

    #[must_use]
    pub fn player(&self, id: PlayerId) -> Option<&PlaySession> {
        self.level_of(id).player(id)
    }

    pub fn join(&mut self, name: &str) -> PlayerId {
        let number = self.last_id + 1;
        let mut uuid = [0; 16];
        uuid[..8].copy_from_slice(&number.to_be_bytes());
        self.join_as(PlayerProfile {
            name: name.to_owned(),
            uuid,
            xuid: number.to_string(),
            play_fab_id: String::new(),
            skin: Arc::new(Skin::default()),
        })
    }

    pub fn join_as(&mut self, profile: PlayerProfile) -> PlayerId {
        let id = self.begin_join(profile);
        self.connect(id);
        id
    }

    pub fn join_as_with_locale(
        &mut self,
        profile: PlayerProfile,
        locale: Option<String>,
    ) -> PlayerId {
        let id = self.begin_join_with_locale(profile, locale);
        self.connect(id);
        id
    }

    pub fn begin_join(&mut self, profile: PlayerProfile) -> PlayerId {
        self.begin_join_with_locale(profile, None)
    }

    fn begin_join_with_locale(
        &mut self,
        profile: PlayerProfile,
        locale: Option<String>,
    ) -> PlayerId {
        self.last_id += 1;
        let id = self.last_id;
        self.here.insert(id);
        self.change(|level, out| level.join_with_locale(id, profile, locale, out));
        id
    }

    pub fn connect(&mut self, id: PlayerId) {
        for response in [PackResponse::HaveAllPacks, PackResponse::Completed] {
            let response = ResourcePackClientResponse { response };
            self.send(id, GamePacket::ResourcePackClientResponse(response));
        }
        let radius = RequestChunkRadius {
            radius: CHUNK_RADIUS,
            max_radius: 4,
        };
        self.send(id, GamePacket::RequestChunkRadius(radius));
        let initialised = SetLocalPlayerAsInitialised { runtime_id: id };
        self.send(id, GamePacket::SetLocalPlayerAsInitialised(initialised));
    }

    pub fn leave(&mut self, id: PlayerId) {
        self.change(|level, out| level.leave(id, out));
    }

    pub fn send(&mut self, id: PlayerId, packet: GamePacket) {
        let world = self.level.whereabouts(id).cloned();
        let world = world.filter(|world| self.worlds.contains_key(world));
        self.change_in(world.as_ref(), |level, out| level.handle(id, packet, out));
    }

    pub fn start(&mut self) {
        self.change(|level, out| level.start(out));
        let names: Vec<WorldName> = self.worlds.keys().cloned().collect();
        for name in &names {
            self.change_in(Some(name), |level, out| level.start(out));
        }
    }

    pub fn tick(&mut self) {
        for copy in std::mem::take(&mut self.ending) {
            self.end_world(&copy);
        }
        for copy in std::mem::take(&mut self.copying) {
            self.open_copy(copy);
        }
        self.change(|level, out| level.tick(out));
        let names: Vec<WorldName> = self.worlds.keys().cloned().collect();
        for name in &names {
            self.change_in(Some(name), |level, out| level.tick(out));
        }
        self.ticks += 1;
    }

    pub fn ticks(&mut self, count: u32) {
        for _ in 0..count {
            self.tick();
        }
    }

    pub fn console(&mut self, line: &str) -> Vec<String> {
        let replies = self.change(|level, out| level.run_console(line, out));
        replies.iter().map(|reply| reply.in_english()).collect()
    }

    pub fn packets(&mut self, id: PlayerId) -> Vec<GamePacket> {
        self.sent.remove(&id).unwrap_or_default()
    }

    #[must_use]
    pub fn kicked(&self, id: PlayerId) -> Option<&Disconnect> {
        self.kicked.get(&id)
    }

    #[must_use]
    pub fn block_at(&self, position: [i32; 3]) -> Option<&str> {
        let blocks = &self.catalog.blocks;
        let state = blocks.state(self.level.world().block(position)?)?;
        Some(&state.name)
    }

    pub(crate) fn change<R: Default>(
        &mut self,
        change: impl FnOnce(&mut Level, &mut Events) -> R,
    ) -> R {
        self.change_in(None, change)
    }

    pub fn change_in<R: Default>(
        &mut self,
        world: Option<&WorldName>,
        change: impl FnOnce(&mut Level, &mut Events) -> R,
    ) -> R {
        let mut out = Vec::new();
        let level = match world {
            Some(name) => self.worlds.get_mut(name),
            None => Some(&mut self.level),
        };
        let Some(level) = level else {
            return R::default();
        };
        let result = change(level, &mut out);
        self.settle(world, out);
        result
    }

    fn settle(&mut self, world: Option<&WorldName>, mut out: Events) {
        let level = match world {
            Some(name) => self.worlds.get_mut(name),
            None => Some(&mut self.level),
        };
        let Some(level) = level else {
            return;
        };
        let stored = self.disk.get(level.name());
        for _ in 0..MAX_ROUNDS {
            for (id, account) in level.take_player_requests() {
                let record = self.stored.get(&account).cloned();
                let loaded = record.map_or(LoadedPlayer::New, |record| {
                    LoadedPlayer::Saved(Box::new(record))
                });
                level.load_player(id, loaded, &mut out);
            }
            let columns = level.take_column_requests();
            for position in &columns {
                let column = stored.and_then(|columns| columns.get(position)).cloned();
                let column = match column {
                    Some(column) => Some(column),
                    None => match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        level.world().generate(*position)
                    })) {
                        Ok(column) => Some(column),
                        Err(_) => {
                            level.fail_column(*position);
                            None
                        }
                    },
                };
                if let Some(column) = column {
                    level.load(*position, column, &mut out);
                }
            }
            let requests = level.take_data_requests();
            if columns.is_empty() && requests.is_empty() {
                break;
            }
            if requests.is_empty() {
                continue;
            }
            let answers = answer_all(self.ledger.as_mut(), requests);
            level.answer_data_requests(answers, &mut out);
        }
        let reports = level.take_reports();
        for (id, event) in out {
            if world.is_none() && !self.here.contains(&id) {
                if let Some(away) = self.level.whereabouts(id).cloned() {
                    self.order(&away, Order::Deliver(id, event));
                }
                continue;
            }
            self.receive(id, event);
        }
        if let Some(world) = world {
            for report in reports {
                if let Report::Returned(traveller) = &report {
                    self.here.insert(traveller.id);
                }
                self.change(|level, out| level.hear_from(world, report, out));
            }
            return;
        }
        for dispatch in self.level.take_dispatches() {
            match dispatch {
                Dispatch::To(world, order) => {
                    if let Order::Arrive(traveller) = &order {
                        self.here.remove(&traveller.id);
                    }
                    if world.is_copy() && matches!(order, Order::Close(_)) {
                        self.ending.push(world.clone());
                    }
                    self.order(&world, order);
                }
                Dispatch::Copy(copy) => self.copying.push(copy),
                Dispatch::Ask(caller, request) => self.requests.push((caller, request)),
                Dispatch::Open { name, is_new } => self.asked.push((name, is_new)),
            }
        }
    }

    fn order(&mut self, world: &WorldName, order: Order) {
        self.change_in(Some(world), |level, out| level.follow(order, out));
    }

    fn receive(&mut self, id: PlayerId, event: LevelEvent) {
        match event {
            LevelEvent::Packets(packets) => match self.sent.entry(id) {
                std::collections::btree_map::Entry::Vacant(entry) => {
                    entry.insert(packets);
                }
                std::collections::btree_map::Entry::Occupied(mut entry) => {
                    entry.get_mut().extend(packets);
                }
            },
            LevelEvent::SharedPacket(packet) => {
                self.sent
                    .entry(id)
                    .or_default()
                    .push(Arc::unwrap_or_clone(packet));
            }
            LevelEvent::Kick(reason) => {
                self.kicked.insert(id, reason);
            }
            LevelEvent::Spawned => {}
        }
    }

    pub fn save(&mut self) {
        let names: Vec<WorldName> = self.worlds.keys().cloned().collect();
        for name in &names {
            self.save_world(Some(name));
        }
        self.save_world(None);
    }

    fn save_world(&mut self, world: Option<&WorldName>) {
        let unsaved = self.change_in(world, |level, _| {
            level.request_save();
            level.take_unsaved()
        });
        let Some(unsaved) = unsaved else {
            return;
        };
        let name = world.cloned().unwrap_or_else(WorldName::default_world);
        let disk = self.disk.entry(name).or_default();
        let columns: Vec<_> = unsaved.columns.iter().map(UnsavedColumn::saved).collect();
        let players: Vec<_> = unsaved.players.iter().map(UnsavedPlayer::saved).collect();
        for column in unsaved.columns {
            disk.insert(column.position, column.column);
        }
        for player in unsaved.players {
            self.stored.insert(player.account, player.record);
        }
        self.change_in(world, |level, _| level.finish_save(&columns, &players));
    }

    #[must_use]
    pub fn stored(&self, account: &AccountKey) -> Option<&PlayerRecord> {
        self.stored.get(account)
    }

    pub fn store(&mut self, account: AccountKey, record: PlayerRecord) {
        self.stored.insert(account, record);
    }
}

fn answer_all(
    ledger: &mut dyn Ledger,
    requests: Vec<(u64, DataRequest)>,
) -> Vec<(u64, DataAnswer)> {
    let (ids, requests): (Vec<u64>, _) = requests.into_iter().unzip();
    let (answers, _) = answer_requests(ledger, requests);
    ids.into_iter().zip(answers).collect()
}

fn flat_world(catalog: &SpawnCatalog) -> World {
    let block = |name| catalog.blocks.default_state(name).unwrap_or_default();
    let ground = (MIN_Y..=GROUND).map(|y| if y == GROUND { STONE } else { AIR });
    let layers: Vec<u32> = ground.map(block).collect();
    World::flat(block(AIR), &layers)
}

fn level_of(
    world: World,
    catalog: &SpawnCatalog,
    game_mode: GameMode,
    time: i64,
    spawn: [f32; 3],
) -> Result<Level, TestError> {
    let settings = LevelSettings {
        game_mode,
        position: spawn,
        world_name: String::new(),
        time,
        daylight_cycle: false,
        max_chunk_radius: CHUNK_RADIUS,
        max_players: MAX_PLAYERS,
    };
    let upgrades = Arc::clone(UPGRADES.as_ref().map_err(TestError::Upgrades)?);
    let mut level = Level::new(world, catalog.clone(), settings).with_upgrades(upgrades);
    level.set_commands(vanilla_commands()?);
    Ok(level)
}
