#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod config;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize, Serializer, de::DeserializeOwned};

pub use config::{ConfigNode, ConfigPlace, ConfigValue, MAX_CONFIG_DEPTH};

pub const EXPORT_PREFIX: &str = "xo1:";
pub const EVENT: &str = "event:";
pub const COMMAND: &str = "command:";
pub const OPTIONS: &str = "options";
pub const PACK: &str = "xo1:pack";
pub const WIRE: &str = "/xo";
pub const MAX_MESSAGE_BYTES: usize = 65_536;
pub const MAX_BLOCK_POSITIONS: usize = 64;
pub const MAP_ITEM_PREFIX: &str = "\0map:";
pub const DYE_ITEM_PREFIX: &str = "\0dye:";

pub type PlayerNumber = u64;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
pub enum Feature {
    Combat,
    Projectiles,
    Hunger,
    Hazards,
    Meals,
    Experience,
    Crafting,
    Furnaces,
    Enchanting,
    Anvils,
    Liquids,
    Gravity,
    Plants,
    Beds,
    Frames,
    Paintings,
    Fire,
    Brewing,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum BlockValue {
    Flag(bool),
    Number(i32),
    Text(String),
}

impl From<bool> for BlockValue {
    fn from(value: bool) -> Self {
        Self::Flag(value)
    }
}

impl From<i32> for BlockValue {
    fn from(value: i32) -> Self {
        Self::Number(value)
    }
}

impl From<&str> for BlockValue {
    fn from(value: &str) -> Self {
        Self::Text(value.to_owned())
    }
}

impl From<String> for BlockValue {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}

impl From<&String> for BlockValue {
    fn from(value: &String) -> Self {
        Self::Text(value.clone())
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CustomItemData {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub max_stack: u8,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct BlockLookData {
    pub light: Option<u8>,
    pub texture: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct CustomBlockData {
    pub id: String,
    pub name: String,
    pub look: BlockLookData,
    pub seconds_to_break: f32,
    pub properties: Vec<(String, Vec<BlockValue>)>,
    pub looks: Vec<(String, BlockValue, BlockLookData)>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct BlockAt {
    pub position: [i32; 3],
    pub name: String,
    pub positions: Vec<[i32; 3]>,
    pub properties: BTreeMap<String, BlockValue>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Mode {
    Survival,
    Creative,
    Adventure,
    Spectator,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct TitleText {
    pub text: String,
    pub subtitle: String,
    pub times: [u16; 3],
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ItemData {
    pub name: String,
    pub count: u16,
    pub display_name: Option<String>,
    pub unbreakable: bool,
    pub enchantments: Vec<(String, u8)>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum ItemDetail {
    Lore(Vec<String>),
    Lock(ItemLock),
    CanDestroy(Vec<String>),
    CanPlaceOn(Vec<String>),
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum ItemLock {
    Slot,
    Inventory,
}

pub const ITEM_DETAILS_PREFIX: &str = "@item:";

pub fn item_name(name: &str) -> (&str, Option<&str>) {
    if let Some((details, base)) = name
        .strip_prefix(ITEM_DETAILS_PREFIX)
        .and_then(|rest| rest.split_once(':'))
    {
        return (base, Some(details));
    }
    (name, None)
}

pub fn item_details(encoded: &str) -> Option<Vec<ItemDetail>> {
    if encoded.len() > 8192
        || !encoded.len().is_multiple_of(2)
        || !encoded.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return None;
    }
    let bytes = (0..encoded.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&encoded[index..index + 2], 16));
    let bytes: Vec<u8> = bytes.collect::<Result<_, _>>().ok()?;
    postcard::from_bytes(&bytes).ok()
}

pub fn detailed_item_name(name: &str, details: &[ItemDetail]) -> Option<String> {
    use std::fmt::Write;
    if details.is_empty() {
        return Some(name.to_owned());
    }
    let bytes = postcard::to_stdvec(details).ok()?;
    if bytes.len() > 4096 {
        return None;
    }
    let mut result = ITEM_DETAILS_PREFIX.to_owned();
    for byte in bytes {
        write!(result, "{byte:02x}").ok()?;
    }
    result.push(':');
    result.push_str(name);
    Some(result)
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct ProjectileData {
    pub kind: String,
    pub gravity: f32,
    pub drag: f32,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct CombatRules {
    pub delay: Option<u32>,
    pub push: Option<[f32; 2]>,
    pub reach: Option<f32>,
    pub has_fall_damage: Option<bool>,
    pub falls: Option<[f32; 2]>,
    pub keeps_items: Option<bool>,
    pub respawns_at_once: Option<bool>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct MenuButton {
    pub text: String,
    pub image: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct MenuData {
    pub menu: u32,
    pub title: String,
    pub text: String,
    pub buttons: Vec<MenuButton>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum FormField {
    Text(String, String, String),
    Slider(String, i32, i32, u16, i32),
    Toggle(String, bool),
    Dropdown(String, Vec<String>),
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum FormValue {
    Text(String),
    Slider(i32),
    Toggle(bool),
    Dropdown(usize),
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ChestSlot {
    pub slot: u8,
    pub item: ItemData,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ChestMenuData {
    pub menu: u32,
    pub title: String,
    pub rows: u8,
    pub slots: Vec<ChestSlot>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum DataOwner {
    Player(PlayerNumber),
    Server,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum DataKind {
    Number,
    Bool,
    Text,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum DataValue {
    Number(i64),
    Bool(bool),
    Text(String),
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum DataAction {
    Get(DataKind),
    Add(i64),
    Take(u32),
    Set(DataValue),
    Remove,
    Top(u8),
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct DataOrder {
    pub request: u32,
    pub owner: DataOwner,
    pub key: String,
    pub is_ranked: bool,
    pub action: DataAction,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct DataPlace {
    pub name: String,
    pub value: i64,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum DataAnswer {
    Done,
    Number(i64),
    Bool(bool),
    Text(String),
    Top(Vec<DataPlace>),
    Failed,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub enum Happening {
    Event(Event),
    Command {
        caller: Option<PlayerNumber>,
        arguments: Vec<Value>,
    },
    Describe,
    Due(u32),
    Menu {
        menu: u32,
        player: PlayerNumber,
        button: Option<u32>,
    },
    Data {
        request: u32,
        answer: DataAnswer,
    },
    Form {
        menu: u32,
        player: PlayerNumber,
        values: Vec<FormValue>,
    },
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum BotSkin {
    Default,
    Invalid,
    Pixels {
        #[serde(serialize_with = "at_once")]
        pixels: Vec<u8>,
        slim: bool,
    },
}

fn at_once<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_bytes(bytes)
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct BotData {
    pub name: String,
    pub name_tag: Option<String>,
    pub skin: BotSkin,
    pub position: Option<[f32; 3]>,
    pub yaw: f32,
    pub delay: u32,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct Steering {
    pub forward: f32,
    pub sideways: f32,
    pub jump: bool,
    pub sprint: bool,
    pub sneak: bool,
    pub pitch: f32,
    pub yaw: f32,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct AllowChanges {
    pub without_drops: bool,
    pub damage: Option<f32>,
    pub without_critical: bool,
    pub keep_items: bool,
    pub respawn_at: Option<[f32; 3]>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub enum DisplayKind {
    Text(String),
    Item(ItemData),
    Block {
        name: String,
        properties: BTreeMap<String, BlockValue>,
    },
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct DisplayData {
    pub kind: DisplayKind,
    pub position: [f32; 3],
    pub scale: f32,
    pub only_for: Option<PlayerNumber>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum WeatherKind {
    Clear,
    Rain,
    Thunder,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct ExplosionData {
    pub position: [f32; 3],
    pub power: f32,
    pub by: Option<PlayerNumber>,
    pub breaks_blocks: bool,
    pub deals_damage: bool,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum BarColour {
    Pink,
    Blue,
    Red,
    Green,
    Yellow,
    #[default]
    Purple,
    RebeccaPurple,
    White,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum BarStyle {
    #[default]
    Solid,
    SixParts,
    TenParts,
    TwelveParts,
    TwentyParts,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct BossBarData {
    pub title: String,
    pub progress: f32,
    pub colour: BarColour,
    pub style: BarStyle,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum ShakeKind {
    Positional,
    Rotational,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
pub enum HudElement {
    PaperDoll,
    Armour,
    ToolTips,
    TouchControls,
    Crosshair,
    HotBar,
    Health,
    ExperienceBar,
    Food,
    AirBubbles,
    HorseHealth,
    Effects,
    ItemText,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct FadeData {
    pub colour: [u8; 3],
    pub times: [u32; 3],
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub enum ViewAim {
    Turned { pitch: f32, yaw: f32 },
    LookingAt([f32; 3]),
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct ViewData {
    pub position: [f32; 3],
    pub aim: ViewAim,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub enum RichDisplayKind {
    Text(String),
    Item(ItemData),
    Block {
        name: String,
        properties: BTreeMap<String, BlockValue>,
    },
    Character(PlayerNumber),
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct RichDisplayData {
    pub kind: RichDisplayKind,
    pub position: [f32; 3],
    pub scale: f32,
    pub only_for: Option<PlayerNumber>,
    pub label: Option<String>,
    pub watching: f32,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum BurstShape {
    SmallBall,
    LargeBall,
    Star,
    Creeper,
    Spray,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Dye {
    Black,
    Red,
    Green,
    Brown,
    Blue,
    Purple,
    Cyan,
    LightGray,
    Gray,
    Pink,
    Lime,
    Yellow,
    LightBlue,
    Magenta,
    Orange,
    White,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct BurstData {
    pub shape: BurstShape,
    pub colours: Vec<Dye>,
    pub fades: Vec<Dye>,
    pub twinkles: bool,
    pub has_trail: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct FireworkData {
    pub bursts: Vec<BurstData>,
    pub flight: u32,
    pub position: [f32; 3],
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum InputLock {
    Camera,
    Movement,
    Walking,
    Sneaking,
    Jumping,
    Mounting,
    Dismounting,
    Forward,
    Backward,
    Left,
    Right,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct AimData {
    pub player: Option<PlayerNumber>,
    pub block: Option<BlockAt>,
    pub distance: f32,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub enum SceneStep {
    Cut(ViewData),
    Glide(ViewData, u32),
    Travel(Vec<ViewData>, u32),
    Follow(PlayerNumber, [f32; 3]),
    Watch(PlayerNumber),
    Wait(u32),
    Fade(FadeData),
    Stay,
    Zoom(f32, u32),
    Shake(ShakeKind, f32, u32),
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct SceneData {
    pub steps: Vec<SceneStep>,
    pub is_locked: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct PictureData {
    pub width: u8,
    pub height: u8,
    pub palette: Vec<[u8; 3]>,
    #[serde(serialize_with = "at_once")]
    pub pixels: Vec<u8>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub enum Event {
    Start,
    Join {
        player: PlayerNumber,
    },
    Leave {
        player: PlayerNumber,
        name: String,
    },
    Chat {
        player: PlayerNumber,
        message: String,
    },
    BreakBlock {
        player: PlayerNumber,
        block: BlockAt,
    },
    PlaceBlock {
        player: PlayerNumber,
        block: BlockAt,
    },
    ClickBlock {
        player: PlayerNumber,
        block: BlockAt,
    },
    DropItem {
        player: PlayerNumber,
        item: String,
    },
    Hurt {
        player: PlayerNumber,
        attacker: Option<PlayerNumber>,
        amount: f32,
    },
    Moved {
        player: PlayerNumber,
        position: [f32; 3],
    },
    Death {
        player: PlayerNumber,
        killer: Option<PlayerNumber>,
    },
    Respawn {
        player: PlayerNumber,
    },
    UseItem {
        player: PlayerNumber,
        item: String,
    },
    ReleaseItem {
        player: PlayerNumber,
        item: String,
        ticks: u32,
    },
    Consume {
        player: PlayerNumber,
        item: String,
    },
    ClickPlayer {
        player: PlayerNumber,
        other: PlayerNumber,
    },
    ProjectileHit {
        projectile: String,
        thrower: Option<PlayerNumber>,
        player: Option<PlayerNumber>,
        block: Option<BlockAt>,
        position: [f32; 3],
        velocity: [f32; 3],
    },
    Prepare,
    Tick,
    Swing {
        player: PlayerNumber,
    },
    WasHurt {
        player: PlayerNumber,
        attacker: Option<PlayerNumber>,
        amount: f32,
    },
    Dying {
        player: PlayerNumber,
        killer: Option<PlayerNumber>,
    },
    Jump {
        player: PlayerNumber,
    },
    Land {
        player: PlayerNumber,
        blocks: f32,
    },
    Sneak {
        player: PlayerNumber,
        is_sneaking: bool,
    },
    HoldSlot {
        player: PlayerNumber,
        slot: u8,
    },
    BrokeBlock {
        player: PlayerNumber,
        block: BlockAt,
    },
    PlacedBlock {
        player: PlayerNumber,
        block: BlockAt,
    },
    PickUpItem {
        player: PlayerNumber,
        item: String,
    },
    PickedUp {
        player: PlayerNumber,
        item: String,
        count: u32,
    },
    Craft {
        player: PlayerNumber,
        item: String,
        count: u32,
    },
    MoveItems {
        player: PlayerNumber,
    },
    Told {
        world: String,
        message: String,
    },
    CopyFailed {
        world: String,
        reason: String,
    },
    SceneEnded {
        player: PlayerNumber,
    },
    WroteSign {
        player: PlayerNumber,
        block: BlockAt,
    },
    Touched {
        player: PlayerNumber,
        display: u64,
        is_hit: bool,
    },
    JoinMessage {
        player: PlayerNumber,
    },
    LeaveMessage {
        name: String,
    },
    ChatFormat {
        player: PlayerNumber,
        message: String,
    },
    DeathMessage {
        player: PlayerNumber,
        killer: Option<PlayerNumber>,
        cause: String,
    },
    Sprint {
        player: PlayerNumber,
        is_sprinting: bool,
    },
    Swim {
        player: PlayerNumber,
        is_swimming: bool,
    },
    Glide {
        player: PlayerNumber,
        is_gliding: bool,
    },
    Fly {
        player: PlayerNumber,
        is_flying: bool,
    },
    ChangeMode {
        player: PlayerNumber,
        mode: Mode,
    },
    OpenContainer {
        player: PlayerNumber,
        block: BlockAt,
    },
    CloseContainer {
        player: PlayerNumber,
        block: BlockAt,
    },
    RunCommand {
        player: PlayerNumber,
        line: String,
    },
    ThrowProjectile {
        player: PlayerNumber,
        projectile: String,
    },
    Explosion {
        position: [f32; 3],
        power: f32,
    },
    Teleport {
        player: PlayerNumber,
        position: [f32; 3],
    },
    Sleep {
        player: PlayerNumber,
        block: BlockAt,
    },
    Wake {
        player: PlayerNumber,
    },
    EffectAdded {
        player: PlayerNumber,
        effect: String,
        level: u8,
        ticks: u32,
    },
    EffectEnded {
        player: PlayerNumber,
        effect: String,
    },
    Healed {
        player: PlayerNumber,
        amount: f32,
    },
    LevelChanged {
        player: PlayerNumber,
        before: u16,
        level: u16,
    },
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub enum Value {
    Integer(i32),
    Decimal(f32),
    Player(PlayerNumber),
    Text(String),
    Bool(bool),
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Kind {
    Integer { min: i32, max: i32 },
    Decimal,
    Player,
    Word,
    Bool,
    Choice(Vec<String>),
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Parameter {
    pub name: String,
    pub kind: Kind,
    pub is_optional: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Blueprint {
    pub description: String,
    pub for_operators: bool,
    pub parameters: Vec<Parameter>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub enum OptionValue {
    Bool(bool),
    U8(u8),
    U16(u16),
    U32(u32),
    I32(i32),
    F32(f32),
    Text(String),
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct OptionEntry {
    pub name: String,
    pub comment: String,
    pub default: OptionValue,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub enum Ask {
    Order(Order),
    Question(Question),
    Verdict(Verdict),
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub enum Verdict {
    Allow,
    Deny(String),
    Say(String),
    Fail(String),
    Blueprint(Blueprint),
    AllowWithoutDrops,
    Options(Vec<OptionEntry>),
    AllowWith(AllowChanges),
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub enum Order {
    Message(PlayerNumber, String),
    Broadcast(String),
    Heal(PlayerNumber, f32),
    Teleport(PlayerNumber, [f32; 3]),
    Give(PlayerNumber, ItemData),
    SetBlock([i32; 3], String, BTreeMap<String, BlockValue>),
    Wake {
        timer: u32,
        ticks: u32,
    },
    Title(PlayerNumber, TitleText),
    ActionBar(PlayerNumber, String),
    Sidebar(PlayerNumber, String, Vec<String>),
    HideSidebar(PlayerNumber),
    Sound(PlayerNumber, String),
    SetGameMode(PlayerNumber, Mode),
    KeepState(PlayerNumber),
    RestoreState(PlayerNumber),
    SetItem(PlayerNumber, u8, Option<ItemData>),
    Hold(PlayerNumber, u8),
    ClearItems(PlayerNumber),
    Fill([i32; 3], [i32; 3], String),
    Menu(PlayerNumber, MenuData),
    Sleep(u32),
    Data(DataOrder),
    SetArmour(PlayerNumber, u8, Option<ItemData>),
    AddEffect(PlayerNumber, String, u8, u32),
    ClearEffects(PlayerNumber),
    SetFood(PlayerNumber, u8),
    Push(PlayerNumber, [f32; 3]),
    Hurt(PlayerNumber, f32),
    CoolDown(PlayerNumber, String, u32),
    Throw(PlayerNumber, ProjectileData, f32),
    SetScore(PlayerNumber, i32),
    Explode([f32; 3], f32),
    ShowHealthBelowNames(String),
    ShowScoresInList(String),
    SetCombat(Option<CombatRules>),
    TurnOff(Feature),
    AddItem(CustomItemData),
    AddBlock(CustomBlockData),
    Steer(PlayerNumber, Steering),
    Swing(PlayerNumber),
    RemoveBot(PlayerNumber),
    PauseHunger(PlayerNumber, bool),
    SetDisplayText(u64, String),
    MoveDisplay(u64, [f32; 3]),
    RemoveDisplay(u64),
    SetWeather(WeatherKind),
    SetTime(i64),
    ShowParticle(String, [f32; 3]),
    Explosion(ExplosionData),
    ShowBossBar(PlayerNumber, BossBarData),
    HideBossBar(PlayerNumber),
    ShowToast(PlayerNumber, String, String),
    ShowPopup(PlayerNumber, String),
    ShowTip(PlayerNumber, String),
    ClearTitle(PlayerNumber),
    StopSound(PlayerNumber, String),
    StopAllSounds(PlayerNumber),
    ShakeCamera(PlayerNumber, ShakeKind, f32, u32),
    HideHud(PlayerNumber, Vec<HudElement>),
    ShowHud(PlayerNumber),
    Fade(PlayerNumber, FadeData),
    Freeze(PlayerNumber),
    Unfreeze(PlayerNumber),
    AllowFlight(PlayerNumber, bool),
    SetWalkSpeed(PlayerNumber, f32),
    SetFlySpeed(PlayerNumber, f32),
    Lift(PlayerNumber, [f32; 3]),
    SetRespawn(PlayerNumber, [f32; 3]),
    Transfer(PlayerNumber, String, u16),
    Kick(PlayerNumber, String),
    Kill(PlayerNumber),
    SetNameTag(PlayerNumber, String),
    ClearNameTag(PlayerNumber),
    SetListName(PlayerNumber, String),
    ClearListName(PlayerNumber),
    HideFrom(PlayerNumber, PlayerNumber),
    ShowTo(PlayerNumber, PlayerNumber),
    SetMaxHealth(PlayerNumber, f32),
    SetExperience(PlayerNumber, u16, f32),
    SetBurning(PlayerNumber, bool),
    Ignite(PlayerNumber, u32),
    Extinguish(PlayerNumber),
    RemoveEffect(PlayerNumber, String),
    SetOffhand(PlayerNumber, Option<ItemData>),
    DamageHeld(PlayerNumber, u32),
    ShowChest(PlayerNumber, ChestMenuData),
    CloseChest(PlayerNumber),
    WriteSign([i32; 3], String),
    SetChestItem([i32; 3], u8, Option<ItemData>),
    PlaySound(String, [f32; 3]),
    Protect(PlayerNumber, u32),
    SendToWorld(PlayerNumber, String),
    KeepLoaded([i32; 3], [i32; 3]),
    CloseCopy(String),
    TellWorld(String, String),
    PlayScene(PlayerNumber, SceneData),
    ReleaseCamera(PlayerNumber),
    ForgetReplay(u64),
    SetReplaySpeed(u64, f32),
    JumpReplay(u64, u32),
    StopReplay(u64),
    DrawMap(String, PictureData),
    EraseMap(String),
    ShowLightning([f32; 3]),
    ClearDroppedItems([i32; 3], [i32; 3]),
    DropItem([f32; 3], ItemData),
    ShowDust([u8; 3], [f32; 3]),
    LaunchFirework(FireworkData),
    PointCompass(PlayerNumber, [f32; 3]),
    LockInput(PlayerNumber, Vec<InputLock>),
    UnlockInput(PlayerNumber),
    SetTextBelowName(PlayerNumber, String),
    PasteBuilding {
        id: u64,
        position: [i32; 3],
        quarters: u8,
        mirrored: bool,
    },
    ForgetBuilding(u64),
    TeleportFacing(PlayerNumber, [f32; 3], [f32; 2]),
    HideHealthBelowNames,
    HideScoresInList,
    AddEffectWithoutParticles(PlayerNumber, String, u8, u32),
    StartConfig(String, String),
    ChangeConfig(ConfigPlace, Vec<ConfigNode>),
    DropItemWithMotion([f32; 3], ItemData, [f32; 3], u32),
    ResetFallDistance(PlayerNumber),
    SetFlying(PlayerNumber, bool),
    SetAbsorption(PlayerNumber, f32),
    SetAlwaysShowNameTag(PlayerNumber, bool),
    SetSkin(
        PlayerNumber,
        #[serde(serialize_with = "at_once")] Vec<u8>,
        bool,
    ),
    ShowForm(PlayerNumber, u32, String, Vec<FormField>),
    CloseForms(PlayerNumber),
    SetNaturalRegeneration(PlayerNumber, bool),
    SetFog(PlayerNumber, Vec<String>),
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub enum Question {
    Players,
    Name(PlayerNumber),
    Position(PlayerNumber),
    Health(PlayerNumber),
    Block([i32; 3]),
    World,
    GameMode(PlayerNumber),
    HeldItem(PlayerNumber),
    IsDefaultWorld,
    Options,
    TakeItem(PlayerNumber, String, u32),
    CountItem(PlayerNumber, String),
    IsCoolingDown(PlayerNumber, String),
    LookDirection(PlayerNumber),
    SpawnBot(BotData),
    IsBot(PlayerNumber),
    Rotation(PlayerNumber),
    ShowDisplay(DisplayData),
    Time,
    IsLoaded([i32; 3]),
    OpenCopy(String),
    IsCopy,
    StartRecording([i32; 3], [i32; 3], u32),
    StopRecording(u64),
    PlayReplay(u64),
    ReplayTick(u64),
    ShowRichDisplay(RichDisplayData),
    AimsAt(PlayerNumber, f32),
    IsOperator(PlayerNumber),
    CopyBuilding([i32; 3], [i32; 3]),
    Cause,
    ReadConfig(ConfigPlace),
    HasConfig(ConfigPlace),
    ConfigNames(ConfigPlace),
    IsSneaking(PlayerNumber),
    IsFlying(PlayerNumber),
    AccountId(PlayerNumber),
    Locale(PlayerNumber),
    HasEffect(PlayerNumber, String),
    DevicePlatform(PlayerNumber),
    InputMode(PlayerNumber),
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub enum Reply {
    Nothing,
    Players(Vec<PlayerNumber>),
    Text(String),
    Position([f32; 3]),
    Number(f32),
    GameMode(Mode),
    Item(ItemData),
    Bool(bool),
    Options(Vec<(String, OptionValue)>),
    Count(u32),
    Direction([f32; 3]),
    Block(BlockAt),
    Player(PlayerNumber),
    Rotation([f32; 2]),
    Display(u64),
    Time(i64),
    Recording(u64),
    Replay(u64),
    Playback(u64),
    Tick(u32),
    Aim(AimData),
    Building(u64),
    Config(Vec<ConfigNode>),
    Names(Vec<String>),
}

pub fn write<T: Serialize>(message: &T) -> Option<Vec<u8>> {
    postcard::to_stdvec(message)
        .ok()
        .filter(|bytes| bytes.len() <= MAX_MESSAGE_BYTES)
}

pub fn read<T: DeserializeOwned>(bytes: &[u8]) -> Option<T> {
    postcard::from_bytes(bytes).ok()
}
