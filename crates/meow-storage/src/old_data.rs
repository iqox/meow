use std::path::Path;

use meow_config::WorldName;
use meow_player::{AccountKey, DataValue, Owner};
use redb::{Database, ReadOnlyTable, ReadableDatabase, ReadableTable, TableDefinition, TableError};

use crate::StorageError;
use crate::database_file::survive;

type OldTable = ReadOnlyTable<&'static [u8], &'static [u8]>;

const VALUES: TableDefinition<&[u8], &[u8]> = TableDefinition::new("data");
const RANKS: TableDefinition<&[u8], &[u8]> = TableDefinition::new("ranks");
const FORMAT: u8 = 1;
const NUMBER: u8 = 1;
const WORDS: u8 = 2;
const RECORD: u8 = 3;
const SERVER: u8 = 0;
const WORLD: u8 = 1;
const XUID: u8 = 2;
const UUID: u8 = 3;
const SIGN: u64 = 1 << 63;

pub(crate) struct OldData {
    pub(crate) values: Vec<OldValue>,
    pub(crate) unreadable: usize,
}

pub(crate) struct OldValue {
    pub(crate) owner: Owner,
    pub(crate) key: String,
    pub(crate) value: DataValue,
    pub(crate) ranked_name: Option<String>,
}

pub(crate) fn read_old_data(file: &Path) -> Result<OldData, StorageError> {
    Ok(survive(|| read(&Database::open(file)?))?)
}

fn read(database: &Database) -> Result<OldData, redb::Error> {
    let mut old = OldData {
        values: Vec::new(),
        unreadable: 0,
    };
    let transaction = database.begin_read()?;
    let table = |definition| match transaction.open_table(definition) {
        Ok(table) => Ok(Some(table)),
        Err(TableError::TableDoesNotExist(_)) => Ok(None),
        Err(err) => Err(redb::Error::from(err)),
    };
    let ranks: Option<OldTable> = table(RANKS)?;
    let Some(values) = table(VALUES)? else {
        return Ok(old);
    };
    for entry in values.iter()? {
        let (place, stored) = entry?;
        let place = place.value();
        let (Some((owner, key)), Some(value)) = (read_place(place), read_value(stored.value()))
        else {
            old.unreadable += 1;
            continue;
        };
        let mut ranked_name = None;
        if let (DataValue::Number(number), Some(ranks)) = (&value, &ranks) {
            let owner = &place[..place.len() - key.len()];
            let name = ranks.get(rank(&key, *number, owner).as_slice())?;
            ranked_name = name.map(|name| String::from_utf8_lossy(name.value()).into_owned());
        }
        old.values.push(OldValue {
            owner,
            key,
            value,
            ranked_name,
        });
    }
    Ok(old)
}

fn read_place(place: &[u8]) -> Option<(Owner, String)> {
    let [tag, length, rest @ ..] = place else {
        return None;
    };
    let (name, key) = rest.split_at_checked(usize::from(*length))?;
    let text = || std::str::from_utf8(name).ok();
    let owner = match *tag {
        SERVER => Owner::Server,
        WORLD => Owner::World(WorldName::parse(text()?).ok()?),
        XUID => Owner::Player(AccountKey::Xuid(text()?.to_owned())),
        UUID => Owner::Player(AccountKey::Uuid(name.try_into().ok()?)),
        _ => return None,
    };
    Some((owner, std::str::from_utf8(key).ok()?.to_owned()))
}

fn read_value(bytes: &[u8]) -> Option<DataValue> {
    let ([FORMAT, kind], rest) = bytes.split_first_chunk()? else {
        return None;
    };
    let (_revision, content) = rest.split_first_chunk::<8>()?;
    let text = || String::from_utf8(content.to_vec()).ok();
    match *kind {
        NUMBER => Some(DataValue::Number(i64::from_le_bytes(
            content.try_into().ok()?,
        ))),
        WORDS => text().map(DataValue::Words),
        RECORD => text().map(DataValue::Record),
        _ => None,
    }
}

fn rank(key: &str, value: i64, owner: &[u8]) -> Vec<u8> {
    let descending = !(value.cast_unsigned() ^ SIGN);
    [key.as_bytes(), &[0], &descending.to_be_bytes(), owner].concat()
}
