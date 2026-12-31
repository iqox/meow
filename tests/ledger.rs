use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use meow_config::WorldName;
use meow_player::{
    AccountKey, Change, ChangeAnswer, ChatLine, Control, DataAnswer, DataError, DataOutcome,
    DataRequest, Found, Key, Ledger, MAX_CHANGE_STEPS, MAX_RECORD_BYTES, MAX_WAITING_DATA_REQUESTS,
    MAX_WORDS_BYTES, MemoryLedger, Module, Modules, Number, Owner, PlayerId, PlayerProfile, Record,
    Setup, SetupError, Standing, Words,
};
use meow_plugins::PluginConfigs;
use meow_protocol::GameMode;
use meow_server::{LedgerOrder, LedgerThread};
use meow_storage::SavedData;
use meow_testing::TestServer;
use redb::{Database, TableDefinition};
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};

const COINS: Number = Number::ranked("test:coins");
const LIVES: Number = Number::new("test:lives");
const TITLE: Words = Words::new("test:title");
const PROFILE: Record = Record::new("test:profile");
const KITS: Record<Vec<String>> = Record::new("test:kits");
const OLD_VALUES: TableDefinition<&[u8], &[u8]> = TableDefinition::new("data");
const OLD_RANKS: TableDefinition<&[u8], &[u8]> = TableDefinition::new("ranks");

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("meow-ledger-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn data(&self) -> SavedData {
        SavedData::open(&self.0).unwrap()
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join("test/saved").join(name)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn player(number: u8) -> Owner {
    Owner::Player(AccountKey::Xuid(number.to_string()))
}

fn change(ledger: &mut dyn Ledger, change: Change) -> ChangeAnswer {
    ledger.change(&[change]).unwrap()[0].clone()
}

fn read<K: Key>(ledger: &mut dyn Ledger, owner: &Owner, key: &K) -> Option<K::Value> {
    let stored = ledger
        .read(&[(owner.clone(), key.name().to_owned())])
        .unwrap();
    let stored = stored[0].clone().unwrap()?;
    Some(K::decode(stored.value).unwrap())
}

fn revision(ledger: &mut dyn Ledger, owner: &Owner, key: &str) -> u64 {
    let stored = ledger.read(&[(owner.clone(), key.to_owned())]).unwrap();
    stored[0].clone().unwrap().map_or(0, |found| found.revision)
}

fn on_both_ledgers(name: &str, check: impl Fn(&mut dyn Ledger)) {
    let folder = Folder::new(name);
    check(&mut folder.data());
    check(&mut MemoryLedger::new());
}

#[test]
fn every_kind_of_value_survives_a_restart() {
    let folder = Folder::new("restart");
    let arena = Owner::World(WorldName::parse("arena").unwrap());
    let kits = vec!["archer".to_owned(), "tank".to_owned()];
    let written = Change::new()
        .add(&player(1), &COINS, 42)
        .add(&player(2), &COINS, i64::MIN)
        .set(&arena, &TITLE, "Año 1".to_owned())
        .set(&arena, &KITS, kits.clone())
        .set(&Owner::Server, &PROFILE, json!({"season": 4}));
    let mut data = folder.data();
    assert_eq!(change(&mut data, written), Ok(vec![42, i64::MIN]));
    data.save().unwrap();

    let file = &mut folder.data();
    assert_eq!(read(file, &player(1), &COINS), Some(42));
    assert_eq!(read(file, &player(2), &COINS), Some(i64::MIN));
    assert_eq!(read(file, &arena, &TITLE), Some("Año 1".to_owned()));
    assert_eq!(read(file, &arena, &KITS), Some(kits));
    assert_eq!(
        read(file, &Owner::Server, &PROFILE),
        Some(json!({"season": 4}))
    );
    assert_eq!(read(file, &player(3), &COINS), None);
}

#[test]
fn a_refused_change_changes_nothing() {
    on_both_ledgers("refused", |ledger| {
        let one = player(1);
        let start = Change::new()
            .add(&one, &COINS, 10)
            .set(&one, &TITLE, "old".to_owned());
        assert_eq!(change(ledger, start), Ok(vec![10]));
        let bought = || Change::new().set(&one, &TITLE, "new".to_owned());
        let old = revision(ledger, &one, TITLE.name());
        let refused = [
            (bought().take(&one, &COINS, 11), DataError::NotEnough),
            (bought().take(&player(2), &COINS, 1), DataError::NotEnough),
            (bought().add(&one, &COINS, i64::MAX), DataError::Invalid),
            (
                bought().add(&one, &Number::owned(TITLE.name()), 1),
                DataError::WrongType,
            ),
            (
                bought().set(&one, &Words::owned(COINS.name()), String::new()),
                DataError::WrongType,
            ),
            (
                bought().replace(&one, &COINS, old + 7, 1),
                DataError::Changed,
            ),
            (bought().replace(&one, &LIVES, 1, 1), DataError::Changed),
            (
                bought().replace(&one, &TITLE, old, "late".to_owned()),
                DataError::Changed,
            ),
        ];
        for (refused, reason) in refused {
            assert_eq!(change(ledger, refused), Err(reason));
            assert_eq!(read(ledger, &one, &COINS), Some(10));
            assert_eq!(read(ledger, &one, &TITLE), Some("old".to_owned()));
            assert_eq!(read(ledger, &one, &LIVES), None);
            assert_eq!(read(ledger, &player(2), &COINS), None);
            assert_eq!(ledger.top(COINS.name(), 9).unwrap().len(), 1);
        }
        let paid = bought().take(&one, &COINS, 10).add(&player(2), &COINS, 10);
        assert_eq!(change(ledger, paid), Ok(vec![0, 10]));
        assert_eq!(read(ledger, &one, &TITLE), Some("new".to_owned()));
    });
}

#[test]
fn a_replacement_notices_a_value_that_was_removed_and_written_again() {
    on_both_ledgers("again", |ledger| {
        let owner = &player(1);
        let text = |text: &str| text.to_owned();
        let first = Change::new().replace(owner, &TITLE, 0, text("first"));
        assert_eq!(change(ledger, first), Ok(vec![]));
        let seen = revision(ledger, owner, TITLE.name());
        assert_eq!(
            change(ledger, Change::new().remove(owner, &TITLE)),
            Ok(vec![])
        );
        assert_eq!(read(ledger, owner, &TITLE), None);
        let again = Change::new().set(owner, &TITLE, text("again"));
        assert_eq!(change(ledger, again), Ok(vec![]));
        let late = Change::new().replace(owner, &TITLE, seen, text("late"));
        assert_eq!(change(ledger, late), Err(DataError::Changed));
        let seen = revision(ledger, owner, TITLE.name());
        let last = Change::new().replace(owner, &TITLE, seen, text("last"));
        assert_eq!(change(ledger, last), Ok(vec![]));
        assert_eq!(read(ledger, owner, &TITLE), Some(text("last")));
    });
}

#[test]
fn what_is_too_large_or_badly_named_never_reaches_a_ledger() {
    let one = &player(1);
    let copy = Owner::World(WorldName::default_world().copy(1));
    let nobody = Owner::Player(AccountKey::Xuid(String::new()));
    let many = |steps| (0..steps).fold(Change::new(), |change, _| change.add(one, &COINS, 1));
    assert!(many(MAX_CHANGE_STEPS).steps().is_ok());
    let text = |length| Change::new().set(one, &TITLE, "a".repeat(length));
    assert!(text(MAX_WORDS_BYTES).steps().is_ok());
    let record = |length| Change::new().set(one, &PROFILE, Value::from("a".repeat(length)));
    assert!(record(MAX_RECORD_BYTES - 2).steps().is_ok());
    let named = |name: &str| Change::new().add(one, &Number::owned(name), 1);
    let long = format!("a:{}", "b".repeat(127));
    let invalid = [
        many(MAX_CHANGE_STEPS + 1),
        text(MAX_WORDS_BYTES + 1),
        text(MAX_WORDS_BYTES + 1).add(one, &COINS, 1),
        record(MAX_RECORD_BYTES - 1),
        Change::new().add(&copy, &COINS, 1),
        Change::new().add(&nobody, &COINS, 1),
        named("coins"),
        named(":coins"),
        named("test:"),
        named("test:my coins"),
        named("test:a\0b"),
        named(&long),
    ];
    for change in invalid {
        assert_eq!(change.steps(), Err(DataError::Invalid));
    }
}

#[test]
fn the_highest_numbers_come_first_and_follow_every_change() {
    let mut server = TestServer::new(GameMode::Survival).unwrap();
    let folder = Folder::new("top");
    server.keep_data_in(folder.data());
    let (bank, events) = Bank::new();
    server.level_mut().install(bank).unwrap();
    for (name, coins) in [("Ana", -10), ("Luis", 0), ("Eva", 50), ("Zoe", 50)] {
        let id = server.join(name);
        server.say(id, &format!("add {coins}"));
    }
    let top = |server: &mut TestServer, count| -> Vec<(String, i64)> {
        let standings = server.ledger().top(COINS.name(), count).unwrap();
        let pair = |standing: Standing| (standing.name, standing.value);
        standings.into_iter().map(pair).collect()
    };
    let named = |list: &[(&str, i64)]| -> Vec<(String, i64)> {
        let pair = |(name, value): &(&str, i64)| ((*name).to_owned(), *value);
        list.iter().map(pair).collect()
    };
    let all = [("Eva", 50), ("Zoe", 50), ("Luis", 0), ("Ana", -10)];
    assert_eq!(top(&mut server, 255), named(&all));
    assert_eq!(top(&mut server, 2), named(&all[..2]));
    assert_eq!(top(&mut server, 0), named(&[]));

    let unnamed = Change::new()
        .add(&player(1), &Number::owned(COINS.name()), 100)
        .remove(&player(3), &COINS);
    assert_eq!(change(server.ledger(), unnamed), Ok(vec![90]));
    let after = [("Ana", 90), ("Zoe", 50), ("Luis", 0)];
    assert_eq!(top(&mut server, 255), named(&after));

    events.try_iter().for_each(drop);
    server.say(1, "top");
    let Ok(Event::Top(Ok(standings))) = events.try_recv() else {
        unreachable!("the callback gets the list");
    };
    assert_eq!(standings.len(), 2);
    assert_eq!(standings[0].owner, player(1));
}

#[test]
fn an_owner_can_read_and_edit_the_file_of_a_value() {
    let folder = Folder::new("readable");
    let mut data = folder.data();
    let uuid = Owner::Player(AccountKey::Uuid([7; 16]));
    let written = Change::new()
        .add(&player(1), &LIVES, 3)
        .add(&uuid, &LIVES, 4)
        .add(&Owner::Server, &LIVES, 5)
        .set(&player(1), &TITLE, "\"King\"\n\\ of \u{7f}ñ".to_owned());
    change(&mut data, written).unwrap();
    data.save().unwrap();
    let source = std::fs::read_to_string(folder.file("lives.toml")).unwrap();
    let expected = "# The server writes this file. Stop it before you edit the values.

[offline_players]
\"07070707070707070707070707070707\" = { value = 4 }

[players]
\"1\" = { value = 3 }

[server]
value = 5
";
    assert_eq!(source, expected);
    let edited = source.replace("value = 3", "value = 30");
    std::fs::write(folder.file("lives.toml"), edited).unwrap();
    let mut data = folder.data();
    assert_eq!(read(&mut data, &player(1), &LIVES), Some(30));
    assert_eq!(read(&mut data, &uuid, &LIVES), Some(4));
    let title = "\"King\"\n\\ of \u{7f}ñ".to_owned();
    assert_eq!(read(&mut data, &player(1), &TITLE), Some(title));
}

#[test]
fn a_file_with_a_mistake_is_named_and_not_touched() {
    let folder = Folder::new("mistake");
    std::fs::create_dir_all(folder.0.join("test/saved")).unwrap();
    for wrong in [
        "[players]\n1 = { value = 3",
        "[players]\n1 = { value = 1.5 }",
        "[players]\n1 = { valeu = 1 }",
        "[offline_players]\nAna = { value = 1 }",
    ] {
        std::fs::write(folder.file("coins.toml"), wrong).unwrap();
        let told = SavedData::open(&folder.0).err().unwrap().to_string();
        assert!(told.contains("coins.toml"), "{told}");
        let kept = std::fs::read_to_string(folder.file("coins.toml")).unwrap();
        assert_eq!(kept, wrong);
    }
}

#[test]
fn strange_names_stay_inside_the_folder_and_apart() {
    let folder = Folder::new("names");
    let inside = folder.0.join("plugin_data");
    let names = [
        "test:con",
        "test:Con",
        "test:com1",
        "test:a/b",
        "test:a%2fb",
        "..:..",
        "a:b:c",
        "a:b.c",
    ];
    let mut data = SavedData::open(&inside).unwrap();
    for (number, name) in names.iter().enumerate() {
        let amount = i64::try_from(number).unwrap();
        let add = Change::new().add(&Owner::Server, &Number::owned(*name), amount);
        change(&mut data, add).unwrap();
    }
    data.save().unwrap();
    assert_eq!(std::fs::read_dir(&folder.0).unwrap().count(), 1);
    let mut data = SavedData::open(&inside).unwrap();
    for (number, name) in names.iter().enumerate() {
        let found = read(&mut data, &Owner::Server, &Number::owned(*name));
        assert_eq!(found, Some(i64::try_from(number).unwrap()), "{name}");
    }
}

#[test]
fn a_disk_that_fails_loses_nothing_once_it_works_again() {
    let folder = Folder::new("disk");
    let blocked = folder.0.join("test");
    std::fs::write(&blocked, "not a folder").unwrap();
    let mut data = folder.data();
    let both = Change::new()
        .add(&player(1), &COINS, 5)
        .add(&player(1), &LIVES, 2);
    assert_eq!(change(&mut data, both), Ok(vec![5, 2]));
    assert!(data.save().is_err());
    assert!(data.has_changes());
    assert_eq!(read(&mut data, &player(1), &COINS), Some(5));
    std::fs::remove_file(&blocked).unwrap();
    data.save().unwrap();
    assert!(!data.has_changes());
    let mut data = folder.data();
    assert_eq!(read(&mut data, &player(1), &COINS), Some(5));
    assert_eq!(read(&mut data, &player(1), &LIVES), Some(2));
    let gone = Change::new().remove(&player(1), &LIVES);
    change(&mut data, gone).unwrap();
    data.save().unwrap();
    assert!(!folder.file("lives.toml").exists());
}

#[test]
fn the_values_and_the_list_of_an_old_file_are_kept() {
    let folder = Folder::new("old");
    let old = folder.0.join("data.redb");
    let place = |owner: &[u8], key: &str| [owner, key.as_bytes()].concat();
    let value = |kind: u8, content: &[u8]| [&[1, kind], [9; 8].as_slice(), content].concat();
    let database = Database::create(&old).unwrap();
    let transaction = database.begin_write().unwrap();
    {
        let mut values = transaction.open_table(OLD_VALUES).unwrap();
        let mut put = |place: Vec<u8>, value: Vec<u8>| {
            values.insert(place.as_slice(), value.as_slice()).unwrap();
        };
        let uuid = [[3, 16].as_slice(), &[7; 16]].concat();
        put(
            place(&[2, 1, b'1'], "test:coins"),
            value(1, &(-40_i64).to_le_bytes()),
        );
        put(
            place(&[2, 1, b'1'], "test:title"),
            value(2, "Año".as_bytes()),
        );
        put(place(&uuid, "test:lives"), value(1, &3_i64.to_le_bytes()));
        put(place(&[0, 0], "test:kits"), value(3, b"[\"archer\"]"));
        put(place(&[2, 1, b'2'], "test:coins"), vec![9, 9]);
        let mut ranks = transaction.open_table(OLD_RANKS).unwrap();
        let order = !((-40_i64).cast_unsigned() ^ (1 << 63));
        let rank = [
            b"test:coins\0".as_slice(),
            &order.to_be_bytes(),
            &[2, 1, b'1'],
        ]
        .concat();
        ranks.insert(rank.as_slice(), b"Ana".as_slice()).unwrap();
    }
    transaction.commit().unwrap();
    drop(database);

    assert_eq!(folder.data().import(&old).unwrap(), 1);
    let mut data = folder.data();
    let uuid = Owner::Player(AccountKey::Uuid([7; 16]));
    assert_eq!(read(&mut data, &player(1), &COINS), Some(-40));
    assert_eq!(read(&mut data, &player(1), &TITLE), Some("Año".to_owned()));
    assert_eq!(read(&mut data, &uuid, &LIVES), Some(3));
    let kits = read(&mut data, &Owner::Server, &KITS);
    assert_eq!(kits, Some(vec!["archer".to_owned()]));
    assert_eq!(read(&mut data, &player(2), &COINS), None);
    let top = data.top(COINS.name(), 9).unwrap();
    assert_eq!(top.len(), 1);
    assert_eq!((top[0].name.as_str(), top[0].value), ("Ana", -40));
}

fn request(change: Change) -> DataRequest {
    DataRequest::Change(change)
}

async fn ask(
    orders: &mpsc::Sender<LedgerOrder>,
    request: DataRequest,
    answers: &mpsc::Sender<(u64, DataAnswer)>,
) {
    let answers = answers.clone();
    let order = LedgerOrder::Answer {
        id: 7,
        request,
        answers,
    };
    assert!(orders.send(order).await.is_ok());
}

#[tokio::test]
async fn two_worlds_changing_the_same_number_lose_nothing() {
    let folder = Folder::new("worlds");
    let ledger = LedgerThread::start(folder.data(), PluginConfigs::default()).unwrap();
    let worlds = [ledger.orders(), ledger.orders()].map(|orders| {
        tokio::spawn(async move {
            let (sender, mut answers) = mpsc::channel(MAX_WAITING_DATA_REQUESTS);
            for _ in 0..250 {
                let add = Change::new().add(&player(1), &COINS, 40);
                ask(&orders, request(add), &sender).await;
            }
            drop(sender);
            let mut totals = Vec::new();
            while let Some((7, Ok(DataOutcome::Changed(total)))) = answers.recv().await {
                totals.extend(total);
            }
            totals
        })
    });
    let mut totals = Vec::new();
    for world in worlds {
        totals.extend(world.await.unwrap());
    }
    totals.sort_unstable();
    let expected: Vec<i64> = (1..=500).map(|count| count * 40).collect();
    assert_eq!(totals, expected);
    ledger.close().await;
    assert_eq!(read(&mut folder.data(), &player(1), &COINS), Some(20_000));
}

#[tokio::test]
async fn changes_reach_the_disk_soon_when_asked_and_when_closing() {
    let folder = Folder::new("closing");
    let ledger = LedgerThread::start(folder.data(), PluginConfigs::default()).unwrap();
    let orders = ledger.orders();
    let (sender, mut answers) = mpsc::channel(1);
    let add = |count| request(Change::new().add(&player(1), &COINS, count));
    let on_disk = || read(&mut folder.data(), &player(1), &COINS);
    ask(&orders, add(1), &sender).await;
    let (_, answer) = answers.recv().await.unwrap();
    assert_eq!(answer, Ok(DataOutcome::Changed(vec![1])));
    let mut waits = 0;
    while on_disk().is_none() {
        waits += 1;
        assert!(waits < 200, "the change never reaches the disk");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    ask(&orders, add(2), &sender).await;
    let (saver, saved) = oneshot::channel();
    assert!(orders.send(LedgerOrder::Save(saver)).await.is_ok());
    saved.await.unwrap().unwrap();
    assert_eq!(on_disk(), Some(3));
    ask(&orders, add(4), &sender).await;
    drop(orders);
    ledger.close().await;
    assert_eq!(on_disk(), Some(7));
}

#[derive(Debug, PartialEq)]
enum Event {
    Changed(Result<Vec<i64>, DataError>),
    Read(Result<Found<i64>, DataError>),
    Top(Result<Vec<Standing>, DataError>),
}

struct Bank {
    events: Sender<Event>,
}

impl Bank {
    fn new() -> (Self, Receiver<Event>) {
        let (events, received) = channel();
        (Self { events }, received)
    }

    fn add(&self, level: &mut Control<'_, Self>, owner: &Owner, coins: i64) {
        let change = Change::new().add(owner, &COINS, coins);
        level.change(change, |bank, _, totals| bank.tell(Event::Changed(totals)));
    }

    fn tell(&self, event: Event) {
        let _ = self.events.send(event);
    }
}

impl Module for Bank {
    type Player = ();

    fn joined(&mut self, level: &mut Control<'_, Self>, id: PlayerId) {
        if !level.name().is_default() {
            let owner = level.account(id).unwrap();
            level.read(&owner, &COINS, |bank, _, found| {
                bank.tell(Event::Read(found));
            });
        }
    }

    fn left(&mut self, level: &mut Control<'_, Self>, _: PlayerId, profile: &PlayerProfile) {
        if level.name().is_default() {
            self.add(level, &Owner::Player(profile.account()), 7);
        }
    }

    fn said(&mut self, level: &mut Control<'_, Self>, id: PlayerId, line: &ChatLine) {
        let owner = level.account(id).unwrap();
        match line.message.split_once(' ') {
            Some(("add", coins)) => self.add(level, &owner, coins.parse().unwrap()),
            Some(("spam", times)) => {
                for _ in 0..times.parse().unwrap() {
                    self.add(level, &owner, 1);
                }
            }
            _ if line.message == "top" => {
                level.top(&COINS, 2, |bank, _, top| bank.tell(Event::Top(top)));
            }
            _ => level.top(&LIVES, 2, move |bank, level, top| {
                level.tell(id, "answered");
                bank.tell(Event::Top(top));
            }),
        }
    }
}

#[test]
fn a_change_made_while_leaving_is_seen_by_the_next_world_and_keeps_the_name() {
    let mut server = TestServer::new(GameMode::Survival).unwrap();
    let (bank, here) = Bank::new();
    server.level_mut().install(bank).unwrap();
    let (bank, there) = Bank::new();
    server
        .add_world_with("arena", GameMode::Survival, |level| level.install(bank))
        .unwrap();
    let ana = server.join("Ana");
    server.console("world tp arena Ana");
    server.ticks(5);
    assert_eq!(server.whereabouts(ana), Some("arena"));
    assert_eq!(here.try_recv(), Ok(Event::Changed(Ok(vec![7]))));
    let Ok(Event::Read(Ok(found))) = there.try_recv() else {
        unreachable!("the arena reads the coins");
    };
    assert_eq!(found.value, Some(7));
    assert_eq!(server.ledger().top(COINS.name(), 1).unwrap()[0].name, "Ana");
}

#[test]
fn a_world_with_too_many_waiting_requests_is_told_and_goes_on() {
    let mut server = TestServer::new(GameMode::Survival).unwrap();
    let (bank, events) = Bank::new();
    server.level_mut().install(bank).unwrap();
    let ana = server.join("Ana");
    server.say(ana, &format!("spam {}", MAX_WAITING_DATA_REQUESTS + 3));
    let answers: Vec<Event> = events.try_iter().collect();
    assert_eq!(answers.len(), MAX_WAITING_DATA_REQUESTS);
    assert_eq!(answers.last(), Some(&Event::Changed(Ok(vec![256]))));
    server.tick();
    let refused: Vec<Event> = events.try_iter().collect();
    assert_eq!(refused.len(), 3);
    assert_eq!(refused[0], Event::Changed(Err(DataError::Busy)));
    server.say(ana, "add 1");
    assert_eq!(events.try_recv(), Ok(Event::Changed(Ok(vec![257]))));
}

#[test]
fn an_answer_that_comes_late_does_no_harm() {
    let mut server = TestServer::new(GameMode::Survival).unwrap();
    let (bank, events) = Bank::new();
    server.level_mut().install(bank).unwrap();
    let ana = server.join("Ana");
    server.say(ana, "top of a number without a list");
    server.leave(ana);
    assert_eq!(events.try_recv(), Ok(Event::Changed(Ok(vec![7]))));
    assert!(events.try_recv().is_err());
    server.tick();
    assert_eq!(events.try_recv(), Ok(Event::Top(Err(DataError::Invalid))));
    let level = server.level_mut();
    let mut out = Vec::new();
    level.answer_data_requests(vec![(999, Err(DataError::NotSaved))], &mut out);
    server.ticks(3);
    assert!(events.try_recv().is_err());
}

struct Unready;

impl Module for Unready {
    type Player = ();

    fn prepare(_: &mut Setup) -> Result<(), SetupError> {
        Err("no password".into())
    }
}

#[test]
fn a_module_that_is_not_ready_says_its_name() {
    let Err(err) = Modules::default().with(|| Unready).prepare() else {
        unreachable!("the module does not start");
    };
    let unready = err.to_string();
    assert!(unready.contains("Unready") && unready.contains("no password"));
}
