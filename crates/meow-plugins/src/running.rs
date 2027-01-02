use std::collections::BTreeMap;
use std::ops::ControlFlow;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use meow_command::{Argument, Call, Target};
use meow_contract::{
    DataAnswer, Event, Happening, ItemData, Mode, Order, Question, Reply as Told, Value, Verdict,
};
use meow_player::{
    AccountKey, Caller, Control, DataError, Effect, Level, MAX_FILLED_BLOCKS, PlaySession,
    PlayerId, PlayerProfile, PlayerView, Reply, Terrain, Zone,
};

use crate::act;
use crate::blocks;
use crate::check::{Ledger, contract_mode, item_data};
use crate::combat::{MAX_EXPLOSIONS, MAX_THROWN_PROJECTILES};
use crate::files;
use crate::fireworks::MAX_FIREWORKS;
use crate::menu::MenuKind;
use crate::plugin::{Compiled, Loaded, PluginError};
use crate::sandbox::{Sandbox, Server};
use crate::scene::MAX_PARTICLES;
use crate::shelf::Shelf;
use crate::traces::Traces;
use crate::world;
use crate::worlds::{MAX_COPIES_PER_TICK, MAX_NOTES_PER_TICK};

pub const MAX_FAILURES: u32 = 3;
const MAX_LATER_ORDERS: usize = 1_024;
const JUDGED: [&str; 9] = [
    "chat",
    "break_block",
    "place_block",
    "click_block",
    "drop_item",
    "hurt",
    "dying",
    "pick_up_item",
    "move_items",
];
const TURNED_OFF: &str = "A plugin of this server stopped working";
static NEXT_START: AtomicU64 = AtomicU64::new(1);

pub(crate) struct RunningPlugin {
    code: Arc<Loaded>,
    sandbox: Option<Sandbox>,
    start: u64,
    world: String,
    is_default_world: bool,
    is_copy: bool,
    time: i64,
    must_start: bool,
    is_draining_data: bool,
    failures: u32,
    later: Vec<Order>,
    pub(crate) ledger: Ledger,
    gone: Traces,
    crowd: BTreeMap<PlayerId, Seen>,
    item_names: Arc<BTreeMap<i32, String>>,
    pub(crate) last_block: BTreeMap<PlayerId, [i32; 3]>,
}

struct Seen {
    name: String,
    position: [f32; 3],
    look_direction: [f32; 3],
    rotation: [f32; 2],
    health: f32,
    game_mode: Mode,
    held: Option<ItemData>,
    is_bot: bool,
    is_operator: bool,
    is_sneaking: bool,
    is_flying: bool,
    account: Option<AccountKey>,
    locale: Option<Arc<str>>,
    controls: meow_player::ClientControls,
    effects: u64,
}

impl Seen {
    fn of(player: &PlayerView<'_, ()>, item_names: &BTreeMap<i32, String>) -> Self {
        let held = player.session.inventory().held().and_then(|stack| {
            let name = item_names.get(&stack.network_id).map(String::as_str);
            item_data(stack, name)
        });
        Self::of_session(player.id, player.profile, player.session, held)
    }

    fn of_session(
        id: PlayerId,
        profile: &PlayerProfile,
        session: &PlaySession,
        held: Option<ItemData>,
    ) -> Self {
        let [pitch, yaw, _] = session.rotation();
        let is_bot = Level::is_puppet(id);
        Self {
            name: profile.name.clone(),
            position: session.position(),
            look_direction: session.aim().1,
            rotation: [pitch, yaw],
            health: session.health(),
            game_mode: contract_mode(session.game_mode()),
            held,
            is_bot,
            is_operator: session.is_operator(),
            is_sneaking: session.pose().sneaking,
            is_flying: session.is_flying(),
            account: (!is_bot).then(|| profile.account()),
            locale: session.locale().cloned(),
            controls: session.client_controls(),
            effects: session
                .effects()
                .fold(0, |bits, active| bits | (1 << active.effect as u32)),
        }
    }
}

struct Acting<'a, 'b> {
    level: &'a mut Control<'b, Shelf>,
    ledger: &'a mut Ledger,
    plugin: &'a str,
    start: u64,
    code: &'a Loaded,
}

struct Judging<'a> {
    world: &'a str,
    is_default_world: bool,
    is_copy: bool,
    cause: &'static str,
    time: i64,
    terrain: Option<&'a Terrain<'a>>,
    crowd: &'a BTreeMap<PlayerId, Seen>,
    later: &'a mut Vec<Order>,
    code: &'a Loaded,
}

impl Server for Acting<'_, '_> {
    fn obey(&mut self, order: Order) {
        if let Some(order) = files::obey(self.code, order) {
            act::obey(self.level, self.ledger, self.plugin, self.start, order);
        }
    }

    fn answer(&mut self, question: Question) -> Told {
        match files::answer(self.code, question) {
            ControlFlow::Break(told) => told,
            ControlFlow::Continue(question) => {
                act::answer(self.level, self.ledger, self.plugin, question)
            }
        }
    }
}

impl Server for Judging<'_> {
    fn obey(&mut self, order: Order) {
        if let Some(order) = files::obey(self.code, order)
            && self.later.len() < MAX_LATER_ORDERS
        {
            self.later.push(order);
        }
    }

    fn answer(&mut self, question: Question) -> Told {
        let question = match files::answer(self.code, question) {
            ControlFlow::Break(told) => return told,
            ControlFlow::Continue(question) => question,
        };
        let seen = |id: PlayerId| self.crowd.get(&id);
        let told = match question {
            Question::Players => Some(Told::Players(self.crowd.keys().copied().collect())),
            Question::Name(id) => seen(id).map(|seen| Told::Text(seen.name.clone())),
            Question::IsSneaking(id) => seen(id).map(|seen| Told::Bool(seen.is_sneaking)),
            Question::IsFlying(id) => seen(id).map(|seen| Told::Bool(seen.is_flying)),
            Question::AccountId(id) => seen(id)
                .and_then(|seen| seen.account.as_ref())
                .map(|account| Told::Text(account.label())),
            Question::DevicePlatform(id) => seen(id)
                .and_then(|seen| seen.controls.platform)
                .map(|platform| Told::Text(platform.name().to_owned())),
            Question::InputMode(id) => seen(id)
                .and_then(|seen| seen.controls.input)
                .map(|mode| Told::Text(mode.name().to_owned())),
            Question::Locale(id) => seen(id)
                .and_then(|seen| seen.locale.as_deref())
                .map(|locale| Told::Text(locale.to_owned())),
            Question::HasEffect(id, name) => seen(id).and_then(|seen| {
                let name = name.strip_prefix(crate::check::NAMESPACE).unwrap_or(&name);
                Effect::named(name)
                    .map(|effect| Told::Bool(seen.effects & (1 << effect as u32) != 0))
            }),
            Question::Position(id) => seen(id).map(|seen| Told::Position(seen.position)),
            Question::Health(id) => seen(id).map(|seen| Told::Number(seen.health)),
            Question::Block(position) => self
                .terrain
                .and_then(|terrain| blocks::seen_block(terrain, position))
                .map(Told::Block),
            Question::World => Some(Told::Text(self.world.to_owned())),
            Question::GameMode(id) => seen(id).map(|seen| Told::GameMode(seen.game_mode)),
            Question::HeldItem(id) => seen(id).and_then(|seen| seen.held.clone()).map(Told::Item),
            Question::IsDefaultWorld => Some(Told::Bool(self.is_default_world)),
            Question::TakeItem(..) | Question::IsCoolingDown(..) => Some(Told::Bool(false)),
            Question::CountItem(..) => Some(Told::Count(0)),
            Question::LookDirection(id) => {
                seen(id).map(|seen| Told::Direction(seen.look_direction))
            }
            Question::SpawnBot(_)
            | Question::ShowDisplay(_)
            | Question::ShowRichDisplay(_)
            | Question::AimsAt(..)
            | Question::CopyBuilding(..)
            | Question::OpenCopy(_)
            | Question::StartRecording(..)
            | Question::StopRecording(_)
            | Question::PlayReplay(_)
            | Question::ReplayTick(_)
            | Question::Options
            | Question::ReadConfig(_)
            | Question::HasConfig(_)
            | Question::ConfigNames(_) => None,
            Question::IsBot(id) => seen(id).map(|seen| Told::Bool(seen.is_bot)),
            Question::IsOperator(id) => seen(id).map(|seen| Told::Bool(seen.is_operator)),
            Question::Rotation(id) => seen(id).map(|seen| Told::Rotation(seen.rotation)),
            Question::Time => Some(Told::Time(self.time)),
            Question::Cause => Some(Told::Text(self.cause.to_owned())),
            Question::IsLoaded(position) => Some(Told::Bool(
                self.terrain
                    .is_some_and(|terrain| world::is_loaded(terrain, position)),
            )),
            Question::IsCopy => Some(Told::Bool(self.is_copy)),
        };
        told.unwrap_or(Told::Nothing)
    }
}

impl RunningPlugin {
    pub(crate) fn new(code: Arc<Loaded>) -> Self {
        let mut plugin = Self {
            code,
            sandbox: None,
            start: 0,
            world: String::new(),
            is_default_world: false,
            is_copy: false,
            time: 0,
            must_start: true,
            is_draining_data: false,
            failures: 0,
            later: Vec::new(),
            ledger: Ledger::new(),
            gone: Traces::default(),
            crowd: BTreeMap::new(),
            item_names: Arc::default(),
            last_block: BTreeMap::new(),
        };
        plugin.open();
        plugin
    }

    pub(crate) fn learn(
        &mut self,
        level: &Control<'_, Shelf>,
        item_names: &Arc<BTreeMap<i32, String>>,
    ) {
        self.world = level.name().to_string();
        self.is_default_world = level.name().is_default();
        self.is_copy = level.name().is_copy();
        self.time = level.time();
        self.item_names = Arc::clone(item_names);
    }

    pub(crate) fn is_instance(&self, name: &str, start: u64) -> bool {
        self.sandbox.is_some() && self.code.compiled.name == name && self.start == start
    }

    pub(crate) fn hears(&self, event: &str) -> bool {
        self.sandbox.is_some() && self.code.compiled.events.contains(event)
    }

    pub(crate) fn take_asked_copy(&mut self, copy: &str) -> bool {
        self.ledger.take_asked_copy(copy)
    }

    fn open(&mut self) {
        self.start = NEXT_START.fetch_add(1, Ordering::Relaxed);
        let Compiled {
            engine, code, name, ..
        } = self.code.compiled.as_ref();
        match Sandbox::open(engine, code, name) {
            Ok(sandbox) => self.sandbox = Some(sandbox),
            Err(error) => {
                self.failures = MAX_FAILURES;
                tracing::error!(plugin = name, %error, "the plugin did not start");
            }
        }
    }

    fn call(&mut self, export: &str, happening: &Happening, server: &mut dyn Server) -> Verdict {
        let Some(sandbox) = &mut self.sandbox else {
            return Verdict::Deny(TURNED_OFF.to_owned());
        };
        let entry = sandbox.entry(export);
        let failed = match entry.and_then(|entry| sandbox.call(entry, happening, server)) {
            Ok(verdict) => return verdict,
            Err(error) => error,
        };
        self.fail(&failed);
        Verdict::Deny(TURNED_OFF.to_owned())
    }

    pub(crate) fn erase_traces(&mut self, level: &mut Control<'_, Shelf>) {
        self.gone.erase(level);
        self.ledger.traces.erase(level);
    }

    fn fail(&mut self, error: &PluginError) {
        self.failures += 1;
        self.sandbox = None;
        self.later.clear();
        self.gone.take_from(&mut self.ledger.traces);
        self.ledger.clear_state();
        self.last_block.clear();
        self.must_start = true;
        self.is_draining_data = false;
        let name = &self.code.compiled.name;
        if self.failures < MAX_FAILURES {
            tracing::error!(plugin = name, %error, "the plugin failed and starts again");
            self.open();
        } else {
            tracing::error!(plugin = name, %error, "the plugin failed too often and is off");
        }
    }

    fn act(
        &mut self,
        level: &mut Control<'_, Shelf>,
        export: &str,
        happening: &Happening,
    ) -> Verdict {
        self.gone.erase(level);
        self.start_if_needed(level);
        let mut ledger = std::mem::replace(&mut self.ledger, Ledger::new());
        let code = Arc::clone(&self.code);
        let mut acting = Acting {
            level,
            ledger: &mut ledger,
            plugin: &code.compiled.name,
            start: self.start,
            code: &code,
        };
        let failures = self.failures;
        let verdict = self.call(export, happening, &mut acting);
        if self.failures != failures {
            ledger.traces.erase(level);
            ledger.clear_state();
        }
        self.ledger = ledger;
        self.gone.erase(level);
        self.time = level.time();
        if self.failures == failures && !matches!(happening, Happening::Menu { button: None, .. }) {
            self.drain_closed_menus(level);
        }
        if self.failures == failures && !self.is_draining_data {
            self.drain_failed_data(level);
        }
        verdict
    }

    pub(crate) fn start_if_needed(&mut self, level: &mut Control<'_, Shelf>) {
        if !self.must_start || self.sandbox.is_none() {
            return;
        }
        self.must_start = false;
        self.world = level.name().to_string();
        self.is_default_world = level.name().is_default();
        self.is_copy = level.name().is_copy();
        self.time = level.time();
        self.tell(level, "start", Event::Start);
    }

    pub(crate) fn forget(&mut self, player: PlayerId) {
        self.crowd.remove(&player);
    }

    pub(crate) fn close_open_menu(&mut self, level: &mut Control<'_, Shelf>, player: PlayerId) {
        if let Some((menu, _)) = self.ledger.open_menus.remove(&player) {
            self.deliver_menu(level, player, menu, None);
        }
    }

    pub(crate) fn answer_menu(
        &mut self,
        level: &mut Control<'_, Shelf>,
        player: PlayerId,
        menu: u32,
        button: Option<u32>,
    ) {
        let Some(&(open, kind)) = self.ledger.open_menus.get(&player) else {
            return;
        };
        if open != menu {
            return;
        }
        if kind == MenuKind::Form || button.is_none() {
            self.ledger.open_menus.remove(&player);
        }
        self.deliver_menu(level, player, menu, button);
    }

    pub(crate) fn submit_form(
        &mut self,
        level: &mut Control<'_, Shelf>,
        player: PlayerId,
        menu: u32,
        values: Vec<meow_contract::FormValue>,
    ) {
        if self.ledger.open_menus.get(&player) == Some(&(menu, MenuKind::Form)) {
            self.ledger.open_menus.remove(&player);
            if let Some(export) = self.any_export() {
                self.act(
                    level,
                    &export,
                    &Happening::Form {
                        menu,
                        player,
                        values,
                    },
                );
            }
        }
    }

    fn deliver_menu(
        &mut self,
        level: &mut Control<'_, Shelf>,
        player: PlayerId,
        menu: u32,
        button: Option<u32>,
    ) {
        if let Some(export) = self.any_export() {
            let happening = Happening::Menu {
                menu,
                player,
                button,
            };
            self.act(level, &export, &happening);
        }
    }

    fn drain_closed_menus(&mut self, level: &mut Control<'_, Shelf>) {
        let failures = self.failures;
        for (player, menu) in std::mem::take(&mut self.ledger.closed_menus) {
            if self.failures != failures || self.sandbox.is_none() {
                break;
            }
            self.deliver_menu(level, player, menu, None);
        }
    }

    pub(crate) fn answer_data(
        &mut self,
        level: &mut Control<'_, Shelf>,
        request: u32,
        answer: Result<DataAnswer, DataError>,
    ) {
        if self.sandbox.is_none() {
            return;
        }
        self.ledger.waiting_data = self.ledger.waiting_data.saturating_sub(1);
        let answer = match answer {
            Ok(answer) => answer,
            Err(error) => {
                let unknowns = &mut self.ledger.unknowns;
                unknowns.note_refusal(&self.code.compiled.name, &error.to_string());
                DataAnswer::Failed
            }
        };
        self.deliver_data(level, request, answer);
    }

    fn deliver_data(&mut self, level: &mut Control<'_, Shelf>, request: u32, answer: DataAnswer) {
        let Some(export) = self.any_export() else {
            return;
        };
        let mut happening = Happening::Data { request, answer };
        if meow_contract::write(&happening).is_none() {
            tracing::warn!(
                plugin = self.code.compiled.name,
                "saved data answer is too large"
            );
            happening = Happening::Data {
                request,
                answer: DataAnswer::Failed,
            };
        }
        self.act(level, &export, &happening);
    }

    fn drain_failed_data(&mut self, level: &mut Control<'_, Shelf>) {
        if self.is_draining_data {
            return;
        }
        self.is_draining_data = true;
        let failures = self.failures;
        while !self.ledger.failed_data.is_empty() {
            for request in std::mem::take(&mut self.ledger.failed_data) {
                if self.failures != failures || self.sandbox.is_none() {
                    self.is_draining_data = false;
                    return;
                }
                self.deliver_data(level, request, DataAnswer::Failed);
            }
        }
        self.is_draining_data = false;
    }

    pub(crate) fn finish_fill(&mut self, level: &mut Control<'_, Shelf>, zone: Zone) {
        blocks::finish(level, &mut self.ledger, &self.code.compiled.name, zone);
    }

    pub(crate) fn tell(
        &mut self,
        level: &mut Control<'_, Shelf>,
        event: &'static str,
        what: Event,
    ) {
        if self.hears(event) {
            let export = format!("xo1:event:{event}");
            self.act(level, &export, &Happening::Event(what));
        }
    }

    pub(crate) fn judge(
        &mut self,
        player: &PlayerView<'_, ()>,
        other: Option<&PlayerView<'_, ()>>,
        terrain: Option<&Terrain<'_>>,
        event: &'static str,
        what: Event,
    ) -> Verdict {
        if !self.hears(event) {
            return Verdict::Allow;
        }
        let mut crowd = std::mem::take(&mut self.crowd);
        crowd.insert(player.id, Seen::of(player, &self.item_names));
        if let Some(other) = other {
            crowd.insert(other.id, Seen::of(other, &self.item_names));
        }
        let verdict = self.inspect(event, what, terrain, &crowd);
        self.crowd = crowd;
        verdict
    }

    pub(crate) fn judge_place(
        &mut self,
        terrain: &Terrain<'_>,
        event: &'static str,
        what: Event,
    ) -> Verdict {
        let crowd = std::mem::take(&mut self.crowd);
        let verdict = self.inspect(event, what, Some(terrain), &crowd);
        self.crowd = crowd;
        verdict
    }

    pub(crate) fn inspect_message(
        &mut self,
        level: &Level,
        event: &str,
        what: Event,
        players: [Option<PlayerId>; 2],
    ) -> Verdict {
        let crowd = players
            .into_iter()
            .flatten()
            .filter_map(|id| {
                let profile = level.profile(id)?;
                let session = level.player(id)?;
                let held = session
                    .inventory()
                    .held()
                    .and_then(|stack| item_data(stack, level.item_name(stack)));
                Some((id, Seen::of_session(id, profile, session, held)))
            })
            .collect();
        self.inspect(event, what, None, &crowd)
    }

    fn inspect(
        &mut self,
        event: &str,
        what: Event,
        terrain: Option<&Terrain<'_>>,
        crowd: &BTreeMap<PlayerId, Seen>,
    ) -> Verdict {
        let mut later = std::mem::take(&mut self.later);
        let world = std::mem::take(&mut self.world);
        let code = Arc::clone(&self.code);
        let mut judging = Judging {
            world: &world,
            is_default_world: self.is_default_world,
            is_copy: self.is_copy,
            time: self.time,
            cause: self.ledger.cause,
            terrain,
            crowd,
            later: &mut later,
            code: &code,
        };
        let export = format!("xo1:event:{event}");
        let failures = self.failures;
        let verdict = self.call(&export, &Happening::Event(what), &mut judging);
        self.world = world;
        if self.failures == failures {
            self.later = later;
        }
        verdict
    }

    fn any_export(&self) -> Option<String> {
        let event = self.code.compiled.events.first();
        let command = self.code.compiled.commands.first();
        event
            .map(|event| format!("xo1:event:{event}"))
            .or_else(|| command.map(|command| command_export(command.name)))
    }
}

fn command_export(command: &str) -> String {
    format!("xo1:command:{}", command.replace('-', "_"))
}

fn target(level: &Control<'_, Shelf>, caller: Caller, target: &Target) -> Option<PlayerId> {
    match (target, caller) {
        (Target::Caller, Caller::Player(id)) => Some(id),
        (Target::Named(wanted), _) => level.players().into_iter().find(|id| {
            let name = level.name_of(*id);
            name.is_some_and(|name| name.eq_ignore_ascii_case(wanted))
        }),
        _ => None,
    }
}

impl RunningPlugin {
    pub(crate) fn code(&self) -> &Arc<Loaded> {
        &self.code
    }

    pub(crate) fn run(
        &mut self,
        level: &mut Control<'_, Shelf>,
        caller: Caller,
        call: &Call,
    ) -> Result<Vec<Reply>, Reply> {
        let mut arguments = Vec::new();
        for argument in &call.arguments {
            arguments.push(match argument {
                Argument::Integer(number) => Value::Integer(*number),
                Argument::Decimal(number) => Value::Decimal(*number),
                Argument::Choice("true") => Value::Bool(true),
                Argument::Choice("false") => Value::Bool(false),
                Argument::Choice(chosen) => Value::Text((*chosen).to_owned()),
                Argument::Word(text) => Value::Text(text.clone()),
                Argument::Player(wanted) => match target(level, caller, wanted) {
                    Some(id) => Value::Player(id),
                    None => return Err(Reply::failed("That player is not in this world")),
                },
                _ => return Err(Reply::failed("That value does not fit")),
            });
        }
        let happening = Happening::Command {
            caller: match caller {
                Caller::Console => None,
                Caller::Player(id) => Some(id),
            },
            arguments,
        };
        let export = command_export(call.command);
        match self.act(level, &export, &happening) {
            Verdict::Say(text) => Ok(vec![Reply::done(text)]),
            Verdict::Fail(text) | Verdict::Deny(text) => Err(Reply::failed(text)),
            Verdict::Allow
            | Verdict::AllowWithoutDrops
            | Verdict::AllowWith(_)
            | Verdict::Blueprint(_)
            | Verdict::Options(_) => Ok(Vec::new()),
        }
    }

    pub(crate) fn ticked(&mut self, level: &mut Control<'_, Shelf>) {
        self.gone.erase(level);
        self.ledger.blocks_left = MAX_FILLED_BLOCKS;
        self.ledger.projectiles_left = MAX_THROWN_PROJECTILES;
        self.ledger.explosions_left = MAX_EXPLOSIONS;
        self.ledger.particles_left = MAX_PARTICLES;
        self.ledger.fireworks_left = MAX_FIREWORKS;
        self.ledger.copies_left = MAX_COPIES_PER_TICK;
        self.ledger.notes_left = MAX_NOTES_PER_TICK;
        if let Some(Err(error)) = self.sandbox.as_mut().map(Sandbox::rest) {
            self.fail(&error);
            self.gone.erase(level);
        }
        self.start_if_needed(level);
        for order in std::mem::take(&mut self.later) {
            act::obey(
                level,
                &mut self.ledger,
                &self.code.compiled.name,
                self.start,
                order,
            );
        }
        self.drain_closed_menus(level);
        self.drain_failed_data(level);
        while let Some(&(due, timer)) = self.ledger.timers.first() {
            if due > level.now() {
                break;
            }
            self.ledger.timers.remove(&(due, timer));
            if let Some(export) = self.any_export() {
                self.act(level, &export, &Happening::Due(timer));
            }
        }
        self.tell(level, "tick", Event::Tick);
        self.time = level.time();
        self.crowd.clear();
        if self.sandbox.is_none()
            || !JUDGED
                .iter()
                .any(|event| self.code.compiled.events.contains(event))
        {
            return;
        }
        for id in level.players() {
            let shared: &Level = level;
            if let (Some(profile), Some(player)) = (shared.profile(id), shared.player(id)) {
                let held = player
                    .inventory()
                    .held()
                    .and_then(|stack| item_data(stack, shared.item_name(stack)));
                self.crowd
                    .insert(id, Seen::of_session(id, profile, player, held));
            }
        }
    }
}
