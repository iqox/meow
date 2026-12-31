use std::collections::BTreeMap;
use std::fs;
use std::io::Write as _;
use std::path::PathBuf;

use flate2::Compression;
use flate2::write::{DeflateEncoder, ZlibEncoder};
use meow_leveldb::{
    Damage, Database, LevelDbError, MAX_BATCH_BYTES, MAX_KEY_BYTES, MAX_VALUE_BYTES, Snapshot, View,
};

const MAGIC: u64 = 0xdb47_7524_8b80_fb57;
const PUT: u64 = 1;
const DELETE: u64 = 0;

type Entry<'a> = (&'a str, u64, u64, &'a str);

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("meow-leveldb-{name}-{}", std::process::id()));
        assert!(fs::create_dir_all(&path).is_ok());
        Self(path)
    }

    fn write(&self, name: &str, bytes: &[u8]) {
        assert!(fs::write(self.0.join(name), bytes).is_ok());
    }

    fn manifest(&self, edits: &[Vec<u8>]) {
        let numbers = [2, 0, 3, 9, 4, 1].map(var).concat();
        let edits = [&[numbers], edits].concat();
        let records: Vec<u8> = edits.iter().flat_map(|edit| full_record(edit)).collect();
        self.write("MANIFEST-000007", &records);
        self.write("CURRENT", b"MANIFEST-000007\n");
    }

    fn entries(&self) -> Result<BTreeMap<String, String>, LevelDbError> {
        let mut entries = BTreeMap::new();
        Snapshot::open(&self.0)?.visit(|key, value| {
            let text = |bytes| String::from_utf8_lossy(bytes).into_owned();
            assert!(entries.insert(text(key), text(value)).is_none());
            Ok::<(), LevelDbError>(())
        })?;
        Ok(entries)
    }

    fn damage(&self) -> Option<Damage> {
        match self.entries() {
            Err(LevelDbError::Damaged { damage, .. }) => Some(damage),
            _ => None,
        }
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn masked_crc(bytes: &[u8]) -> u32 {
    let crc = !bytes.iter().fold(u32::MAX, |crc, byte| {
        (0..8).fold(crc ^ u32::from(*byte), |crc, _| {
            (crc >> 1) ^ (0x82f6_3b78 * (crc & 1))
        })
    });
    crc.rotate_right(15).wrapping_add(0xa282_ead8)
}

fn var(mut value: u64) -> Vec<u8> {
    let mut bytes = Vec::new();
    while value >= 0x80 {
        bytes.push(value.to_le_bytes()[0] | 0x80);
        value >>= 7;
    }
    bytes.push(value.to_le_bytes()[0]);
    bytes
}

fn prefixed(bytes: &[u8]) -> Vec<u8> {
    [var(bytes.len() as u64), bytes.to_vec()].concat()
}

fn record(kind: u8, payload: &[u8]) -> Vec<u8> {
    let length = u16::try_from(payload.len()).unwrap_or_default();
    let checksum = masked_crc(&[&[kind], payload].concat());
    let mut bytes = checksum.to_le_bytes().to_vec();
    bytes.extend(length.to_le_bytes());
    bytes.push(kind);
    bytes.extend(payload);
    bytes
}

fn full_record(payload: &[u8]) -> Vec<u8> {
    record(1, payload)
}

fn added(level: u64, table: u64) -> Vec<u8> {
    let range = [prefixed(b"a"), prefixed(b"z")].concat();
    [var(7), var(level), var(table), var(1_000), range].concat()
}

fn removed(level: u64, table: u64) -> Vec<u8> {
    [var(6), var(level), var(table)].concat()
}

fn log_number(number: u64) -> Vec<u8> {
    [var(2), var(number)].concat()
}

fn block(entries: &[(Vec<u8>, Vec<u8>)]) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut previous: &[u8] = &[];
    for (key, value) in entries {
        let shared = key
            .iter()
            .zip(previous)
            .take_while(|(left, right)| left == right)
            .count();
        bytes.extend(var(shared as u64));
        bytes.extend(var((key.len() - shared) as u64));
        bytes.extend(var(value.len() as u64));
        bytes.extend(&key[shared..]);
        bytes.extend(value);
        previous = key;
    }
    bytes.extend(0_u32.to_le_bytes());
    bytes.extend(1_u32.to_le_bytes());
    bytes
}

fn packed(content: &[u8], compression: u8) -> Vec<u8> {
    let stored = match compression {
        2 => {
            let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
            assert!(encoder.write_all(content).is_ok());
            encoder.finish().unwrap_or_default()
        }
        4 => {
            let mut encoder = DeflateEncoder::new(Vec::new(), Compression::fast());
            assert!(encoder.write_all(content).is_ok());
            encoder.finish().unwrap_or_default()
        }
        _ => content.to_vec(),
    };
    let mut bytes = [stored, vec![compression]].concat();
    let checksum = masked_crc(&bytes);
    bytes.extend(checksum.to_le_bytes());
    bytes
}

fn table(compression: u8, blocks: &[&[Entry<'_>]]) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut index = Vec::new();
    for entries in blocks {
        let entries: Vec<(Vec<u8>, Vec<u8>)> = entries
            .iter()
            .map(|(key, sequence, kind, value)| {
                let trailer = (sequence << 8 | kind).to_le_bytes();
                (
                    [key.as_bytes(), &trailer].concat(),
                    value.as_bytes().to_vec(),
                )
            })
            .collect();
        let stored = packed(&block(&entries), compression);
        let last = entries.last().map(|(key, _)| key.clone());
        let handle = [var(bytes.len() as u64), var(stored.len() as u64 - 5)].concat();
        index.push((last.unwrap_or_default(), handle));
        bytes.extend(stored);
    }
    let stored = packed(&block(&index), compression);
    let mut footer = [var(0), var(0)].concat();
    footer.extend(var(bytes.len() as u64));
    footer.extend(var(stored.len() as u64 - 5));
    footer.resize(40, 0);
    footer.extend(MAGIC.to_le_bytes());
    [bytes, stored, footer].concat()
}

fn batch(first: u64, operations: &[(&str, Option<&str>)]) -> Vec<u8> {
    let mut bytes = first.to_le_bytes().to_vec();
    let count = u32::try_from(operations.len()).unwrap_or_default();
    bytes.extend(count.to_le_bytes());
    for (key, value) in operations {
        bytes.push(u8::from(value.is_some()));
        bytes.extend(prefixed(key.as_bytes()));
        if let Some(value) = value {
            bytes.extend(prefixed(value.as_bytes()));
        }
    }
    bytes
}

fn found(entries: &[(&str, &str)]) -> BTreeMap<String, String> {
    entries
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect()
}

fn one_table(folder: &Folder, bytes: &[u8]) {
    folder.manifest(&[added(0, 5)]);
    folder.write("000005.ldb", bytes);
}

#[test]
fn the_latest_version_of_each_key_wins() {
    let folder = Folder::new("latest");
    let old = table(
        4,
        &[
            &[("chunk1", 1, PUT, "old"), ("chunk2", 2, PUT, "same")],
            &[("gone", 3, PUT, "x"), ("player", 4, PUT, "first")],
        ],
    );
    let new = table(
        2,
        &[&[
            ("chunk1", 9, PUT, "new"),
            ("chunk1", 5, PUT, "middle"),
            ("gone", 8, DELETE, ""),
        ]],
    );
    folder.manifest(&[added(1, 5), added(0, 6), log_number(7)]);
    folder.write("000005.ldb", &old);
    folder.write("000006.sst", &new);
    folder.write(
        "000008.log",
        &full_record(&batch(10, &[("player", Some("last")), ("chunk2", None)])),
    );
    folder.write("000003.log", b"an old log that is no longer used");
    folder.write("000004.ldb", b"a table that was replaced");
    assert_eq!(
        folder.entries().ok(),
        Some(found(&[("chunk1", "new"), ("player", "last")]))
    );
}

#[test]
fn the_manifest_decides_which_tables_exist() {
    let folder = Folder::new("manifest");
    let order = [var(1), prefixed(b"leveldb.BytewiseComparator")].concat();
    let moved = [removed(0, 5), added(1, 5), var(5), var(1), prefixed(b"k")].concat();
    let first = [
        order,
        added(0, 5),
        added(0, 6),
        var(3),
        var(9),
        var(4),
        var(1),
    ]
    .concat();
    folder.manifest(&[first, moved, removed(0, 6)]);
    folder.write("000005.ldb", &table(0, &[&[("a", 1, PUT, "kept")]]));
    folder.write("000006.ldb", &table(0, &[&[("b", 2, PUT, "removed")]]));
    assert_eq!(folder.entries().ok(), Some(found(&[("a", "kept")])));

    folder.write("CURRENT", b"MANIFEST-000007\r\n");
    assert_eq!(folder.entries().ok(), Some(found(&[("a", "kept")])));

    folder.manifest(&[[var(1), prefixed(b"reverse")].concat()]);
    assert_eq!(
        folder.damage(),
        Some(Damage::KeyOrder("reverse".to_owned()))
    );
    folder.manifest(&[var(8)]);
    assert_eq!(folder.damage(), Some(Damage::UnknownRecord(8)));
    folder.write("CURRENT", b"../MANIFEST-000007\n");
    assert_eq!(folder.damage(), Some(Damage::Current));
}

#[test]
fn logs_join_split_records_and_stop_at_an_unfinished_one() {
    let folder = Folder::new("log");
    folder.manifest(&[log_number(0)]);
    let long = "v".repeat(70_000);
    let payload = batch(1, &[("long", Some(&long))]);
    let room = 32 * 1024 - 7;
    let mut log = record(2, &payload[..room]);
    log.extend(record(3, &payload[room..2 * room]));
    log.extend(record(4, &payload[2 * room..]));
    let padding = 3 * 32 * 1024 - log.len();
    log.extend(vec![0; padding]);
    log.extend(full_record(&batch(2, &[("short", Some("1"))])));
    let finished = log.len();
    log.extend(full_record(&batch(3, &[("lost", Some("1"))])));
    for end in finished..log.len() {
        folder.write("000009.log", &log[..end]);
        let entries = folder.entries().unwrap_or_default();
        assert_eq!(entries.get("long"), Some(&long));
        assert_eq!(entries.len(), 2, "{end}");
    }
    log[20] ^= 1;
    folder.write("000009.log", &log);
    assert_eq!(folder.damage(), Some(Damage::Checksum));
    folder.write("000009.log", &record(3, &payload[..10]));
    assert_eq!(folder.damage(), Some(Damage::Fragment));
}

#[test]
fn every_damaged_byte_of_a_table_is_noticed() {
    let folder = Folder::new("damage");
    for compression in [0, 2, 4] {
        let bytes = table(compression, &[&[("a", 1, PUT, "1"), ("ab", 2, PUT, "2")]]);
        one_table(&folder, &bytes);
        assert_eq!(
            folder.entries().ok(),
            Some(found(&[("a", "1"), ("ab", "2")]))
        );
        for at in 0..bytes.len() {
            let unused = bytes.len() - 48 + 2..bytes.len() - 8;
            let mut damaged = bytes.clone();
            damaged[at] ^= 0x41;
            one_table(&folder, &damaged);
            let entries = folder.entries();
            if !unused.contains(&at) && at < bytes.len() - 48 {
                assert!(entries.is_err(), "{compression} {at}");
            }
        }
        for end in 0..bytes.len() {
            one_table(&folder, &bytes[..end]);
            assert!(folder.entries().is_err());
        }
    }
    one_table(&folder, &table(1, &[&[("a", 1, PUT, "1")]]));
    assert_eq!(folder.damage(), Some(Damage::Compression(1)));
    let mut missing = Folder::new("missing");
    missing.manifest(&[added(0, 5)]);
    assert!(matches!(missing.entries(), Err(LevelDbError::File { .. })));
    missing.0.push("nowhere");
    assert!(matches!(missing.entries(), Err(LevelDbError::File { .. })));
}

#[test]
fn a_block_that_grows_past_the_limit_is_refused() {
    let folder = Folder::new("bomb");
    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::best());
    let zeros = vec![0; 1024 * 1024];
    for _ in 0..=64 {
        assert!(encoder.write_all(&zeros).is_ok());
    }
    let mut bytes = encoder.finish().unwrap_or_default();
    bytes.push(4);
    let checksum = masked_crc(&bytes);
    bytes.extend(checksum.to_le_bytes());
    let mut footer = [var(0), var(0), var(0), var(bytes.len() as u64 - 5)].concat();
    footer.resize(40, 0);
    footer.extend(MAGIC.to_le_bytes());
    one_table(&folder, &[bytes, footer].concat());
    assert_eq!(folder.damage(), Some(Damage::BlockSize));
}

#[test]
fn a_database_that_changes_while_it_is_read_is_refused() {
    let folder = Folder::new("changed");
    folder.manifest(&[log_number(3)]);
    let first = full_record(&batch(1, &[("a", Some("1"))]));
    folder.write("000003.log", &first);
    let Ok(snapshot) = Snapshot::open(&folder.0) else {
        unreachable!("the database is valid");
    };
    let visit = |edit: &dyn Fn()| {
        snapshot.visit(|_, _| {
            edit();
            Ok::<(), LevelDbError>(())
        })
    };
    assert!(visit(&|| {}).is_ok());
    let more = [first, full_record(&batch(2, &[("b", Some("2"))]))].concat();
    let changed = visit(&|| folder.write("000003.log", &more));
    assert!(matches!(changed, Err(LevelDbError::Changed)));
    let changed = visit(&|| folder.write("CURRENT", b"MANIFEST-000009\n"));
    assert!(matches!(changed, Err(LevelDbError::Changed)));
}

#[test]
fn a_manifest_without_its_numbers_is_refused() {
    let folder = Folder::new("incomplete");
    folder.manifest(&[]);
    assert_eq!(folder.entries().ok(), Some(found(&[])));
    for manifest in [Vec::new(), vec![0; 4096], full_record(&added(0, 5))] {
        folder.write("MANIFEST-000007", &manifest);
        assert_eq!(folder.damage(), Some(Damage::Incomplete));
    }
}

#[test]
fn a_small_table_cannot_ask_for_endless_work_or_memory() {
    let folder = Folder::new("greedy");
    let long = "k".repeat(4096);
    one_table(&folder, &table(4, &[&[(&long, 1, PUT, "")]]));
    assert_eq!(folder.damage(), Some(Damage::KeySize));

    let stored = packed(&block(&[]), 0);
    let handle = [var(0), var(stored.len() as u64 - 5)].concat();
    let index = [(b"a".to_vec(), handle.clone()), (b"b".to_vec(), handle)];
    let index = packed(&block(&index), 0);
    let mut footer = [var(0), var(0)].concat();
    footer.extend(var(stored.len() as u64));
    footer.extend(var(index.len() as u64 - 5));
    footer.resize(40, 0);
    footer.extend(MAGIC.to_le_bytes());
    one_table(&folder, &[stored, index, footer].concat());
    assert_eq!(folder.damage(), Some(Damage::BlockOrder));
}

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed | 1)
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn up_to(&mut self, bound: usize) -> usize {
        (self.next_u64() as usize) % bound
    }

    fn bytes(&mut self, len: usize) -> Vec<u8> {
        let mut out = vec![0_u8; len];
        for chunk in out.chunks_mut(8) {
            let word = self.next_u64().to_le_bytes();
            chunk.copy_from_slice(&word[..chunk.len()]);
        }
        out
    }
}

fn assert_send<T: Send>(_: &T) {}

fn sample_key(rng: &mut Rng, space: usize) -> Vec<u8> {
    let slot = rng.up_to(space);
    match slot % 5 {
        0 => Vec::new(),
        1 => format!("chunk:{slot:04}").into_bytes(),
        2 => [
            format!("chunk:{:04}", slot / 3).as_bytes(),
            &[0, (slot & 0xff) as u8],
        ]
        .concat(),
        3 => (slot as u32).to_le_bytes().to_vec(),
        _ => format!("player:{slot:05}:inventory").into_bytes(),
    }
}

fn sample_value(rng: &mut Rng, max_len: usize) -> Vec<u8> {
    let len = rng.up_to(max_len + 1);
    if rng.up_to(3) == 0 {
        vec![(rng.next_u64() & 0xff) as u8; len]
    } else {
        rng.bytes(len)
    }
}

type ByteMap = BTreeMap<Vec<u8>, Vec<u8>>;
type BatchOp = (Vec<u8>, Option<Vec<u8>>);

fn collect_view(view: &View) -> Result<ByteMap, LevelDbError> {
    let mut map = BTreeMap::new();
    let mut prev: Option<Vec<u8>> = None;
    view.visit(|key, value| {
        if let Some(last) = &prev {
            assert!(last.as_slice() < key);
        }
        prev = Some(key.to_vec());
        assert!(map.insert(key.to_vec(), value.to_vec()).is_none());
        Ok::<(), LevelDbError>(())
    })?;
    Ok(map)
}

fn collect_snapshot(path: &std::path::Path) -> Result<ByteMap, LevelDbError> {
    let mut map = BTreeMap::new();
    Snapshot::open(path)?.visit(|key, value| {
        assert!(map.insert(key.to_vec(), value.to_vec()).is_none());
        Ok::<(), LevelDbError>(())
    })?;
    Ok(map)
}

fn dir_names(path: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(path)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn random_writes_reopens_and_compaction_match_btreemap_and_snapshot() {
    let folder = Folder::new("random-rw");
    let _ = fs::remove_dir_all(&folder.0);
    let mut rng = Rng::new(0x5eed_cafe_1234_5678);
    let mut expected: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();
    let mut db = Database::open(&folder.0, 512 * 1024).unwrap();
    assert_send(&db);

    assert!(matches!(
        db.write(&[(vec![b'k'; MAX_KEY_BYTES + 1], Some(vec![1]))]),
        Err(LevelDbError::KeyTooLarge(_))
    ));
    assert!(matches!(
        db.write(&[(vec![b'k'], Some(vec![0; MAX_VALUE_BYTES + 1]))]),
        Err(LevelDbError::ValueTooLarge(_))
    ));
    let chunk = vec![7_u8; 30 * 1024 * 1024];
    let oversized_batch: Vec<BatchOp> = (0_u8..9).map(|i| (vec![i], Some(chunk.clone()))).collect();
    const {
        assert!(MAX_BATCH_BYTES < 9 * 30 * 1024 * 1024);
    }
    assert!(matches!(
        db.write(&oversized_batch),
        Err(LevelDbError::BatchTooLarge(_))
    ));
    drop(oversized_batch);
    drop(chunk);

    for round in 0..220 {
        let batch_len = 15 + rng.up_to(15);
        let mut ops = Vec::with_capacity(batch_len);
        for _ in 0..batch_len {
            let key = sample_key(&mut rng, 900);
            if rng.up_to(4) == 0 {
                expected.remove(&key);
                ops.push((key, None));
            } else {
                let max_val = if rng.up_to(12) == 0 { 42_000 } else { 4_500 };
                let val = sample_value(&mut rng, max_val);
                expected.insert(key.clone(), val.clone());
                ops.push((key, Some(val)));
            }
        }
        db.write(&ops).unwrap();

        if round % 55 == 54 {
            db.check().unwrap();
            drop(db);
            db = Database::open(&folder.0, 512 * 1024).unwrap();
            db.check().unwrap();
            for _ in 0..80 {
                let probe = sample_key(&mut rng, 900);
                assert_eq!(db.get(&probe).unwrap().as_ref(), expected.get(&probe));
            }
            let lo = b"chunk:0100".to_vec();
            let hi = b"chunk:0400".to_vec();
            let expected_range: Vec<(Vec<u8>, Vec<u8>)> = expected
                .range(lo.clone()..=hi.clone())
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            assert_eq!(db.range(&lo, &hi).unwrap(), expected_range);
            assert!(db.range(&hi, &lo).unwrap().is_empty());
        }
    }

    assert_eq!(collect_view(&db.view()).unwrap(), expected);
    assert_eq!(collect_snapshot(&folder.0).unwrap(), expected);

    db.compact().unwrap();
    db.check().unwrap();
    assert_eq!(collect_view(&db.view()).unwrap(), expected);
    for (key, val) in &expected {
        assert_eq!(db.get(key).unwrap().as_ref(), Some(val));
    }

    drop(db);
    assert_eq!(collect_snapshot(&folder.0).unwrap(), expected);
    let reopened = Database::open(&folder.0, 256 * 1024).unwrap();
    assert_eq!(collect_view(&reopened.view()).unwrap(), expected);
}

#[test]
fn crash_at_any_cut_of_newest_log_recovers_exact_whole_writes() {
    let source = Folder::new("crash-log-src");
    let _ = fs::remove_dir_all(&source.0);
    let mut rng = Rng::new(0x9988_7766_5544_3322);
    let mut db = Database::open(&source.0, 256 * 1024).unwrap();
    let mut states: Vec<BTreeMap<Vec<u8>, Vec<u8>>> = vec![BTreeMap::new()];
    let mut current = BTreeMap::new();

    for step in 0..20 {
        let count = 1 + rng.up_to(6);
        let mut ops = Vec::with_capacity(count + 1);
        let step_key = format!("step:{step:02}").into_bytes();
        let step_val = step.to_string().into_bytes();
        current.insert(step_key.clone(), step_val.clone());
        ops.push((step_key, Some(step_val)));
        for idx in 0..count {
            let key = format!("k:{:02}", (step * 3 + idx) % 18).into_bytes();
            if rng.up_to(4) == 0 {
                current.remove(&key);
                ops.push((key, None));
            } else {
                let len = if step % 5 == 2 && idx == 0 {
                    70_000
                } else {
                    40 + rng.up_to(600)
                };
                let val = sample_value(&mut rng, len);
                current.insert(key.clone(), val.clone());
                ops.push((key, Some(val)));
            }
        }
        db.write(&ops).unwrap();
        states.push(current.clone());
    }
    drop(db);

    let log_name = dir_names(&source.0)
        .into_iter()
        .filter(|n| n.ends_with(".log"))
        .max()
        .unwrap();
    let log_bytes = fs::read(source.0.join(&log_name)).unwrap();
    assert!(log_bytes.len() > 2 * 32 * 1024);

    let mut cuts: Vec<usize> = (0..=24).collect();
    for boundary in [32 * 1024, 64 * 1024] {
        if boundary < log_bytes.len() {
            for at in boundary.saturating_sub(8)..=(boundary + 8).min(log_bytes.len()) {
                cuts.push(at);
            }
        }
    }
    let stride = (log_bytes.len() / 30).max(1);
    cuts.extend((0..log_bytes.len()).step_by(stride));
    cuts.push(log_bytes.len());
    cuts.sort_unstable();
    cuts.dedup();

    let mut achieved = 0_usize;
    for cut in cuts {
        let trial = Folder::new("crash-log-cut");
        let _ = fs::remove_dir_all(&trial.0);
        fs::create_dir_all(&trial.0).unwrap();
        for name in dir_names(&source.0) {
            if name == "LOCK" {
                continue;
            }
            if name == log_name {
                fs::write(trial.0.join(&name), &log_bytes[..cut]).unwrap();
            } else {
                fs::copy(source.0.join(&name), trial.0.join(&name)).unwrap();
            }
        }
        let recovered = Database::open(&trial.0, 128 * 1024).unwrap();
        let got = collect_view(&recovered.view()).unwrap();
        achieved += states[achieved..].iter().position(|s| *s == got).unwrap();
    }
    assert_eq!(achieved, states.len() - 1);

    let tail_damaged = Folder::new("crash-log-tail-crc");
    let _ = fs::remove_dir_all(&tail_damaged.0);
    fs::create_dir_all(&tail_damaged.0).unwrap();
    for name in dir_names(&source.0) {
        if name != "LOCK" {
            fs::copy(source.0.join(&name), tail_damaged.0.join(&name)).unwrap();
        }
    }
    let mut damaged_tail = log_bytes;
    let last_idx = damaged_tail.len() - 1;
    damaged_tail[last_idx] ^= 0x55;
    fs::write(tail_damaged.0.join(&log_name), &damaged_tail).unwrap();
    let recovered = Database::open(&tail_damaged.0, 128 * 1024).unwrap();
    let got = collect_view(&recovered.view()).unwrap();
    assert_eq!(got, states[states.len() - 2]);
}

#[test]
fn crash_between_flush_and_merge_steps_cleans_leftovers_and_missing_current_fails() {
    let orphan = Folder::new("missing-current");
    orphan.write("000002.log", b"orphan log");
    assert!(Database::open(&orphan.0, 64 * 1024).is_err());
    assert!(!orphan.0.join("CURRENT").exists());

    let orphan_table = Folder::new("missing-current-ldb");
    orphan_table.write("000005.ldb", b"orphan table");
    assert!(Database::open(&orphan_table.0, 64 * 1024).is_err());
    assert!(!orphan_table.0.join("CURRENT").exists());

    let folder = Folder::new("crash-steps");
    let _ = fs::remove_dir_all(&folder.0);
    let mut rng = Rng::new(42);
    let mut expected = BTreeMap::new();
    let mut db = Database::open(&folder.0, 256 * 1024).unwrap();
    for i in 0..90 {
        let key = format!("entry:{i:04}").into_bytes();
        let val = rng.bytes(55_000);
        expected.insert(key.clone(), val.clone());
        db.write(&[(key, Some(val))]).unwrap();
    }
    let tail_key = b"in-active-log".to_vec();
    let tail_val = b"survived".to_vec();
    expected.insert(tail_key.clone(), tail_val.clone());
    db.write(&[(tail_key, Some(tail_val))]).unwrap();
    drop(db);

    folder.write("000001.log", b"stale old log from before flush");
    folder.write("000900.ldb", b"partial uncommitted flush table");
    folder.write("000901.ldb", b"partial uncommitted merge table");
    folder.write("MANIFEST-000902", b"unfinished manifest");
    folder.write("000902.dbtmp", b"MANIFEST-000902\n");
    folder.write("CURRENT.tmp", b"MANIFEST-000902\n");

    let reopened = Database::open(&folder.0, 256 * 1024).unwrap();
    reopened.check().unwrap();
    assert_eq!(collect_view(&reopened.view()).unwrap(), expected);

    let names = dir_names(&folder.0);
    for leftover in [
        "000001.log",
        "000900.ldb",
        "000901.ldb",
        "MANIFEST-000902",
        "000902.dbtmp",
        "CURRENT.tmp",
    ] {
        assert!(!names.iter().any(|n| n == leftover), "{leftover}");
    }
}

#[test]
fn view_holds_its_picture_across_flushes_and_merges_and_deletes_obsolete_files_on_drop() {
    let folder = Folder::new("view-isolation");
    let _ = fs::remove_dir_all(&folder.0);
    let mut rng = Rng::new(0x1357_9bdf_2468_ace0);
    let mut db = Database::open(&folder.0, 256 * 1024).unwrap();
    let mut frozen = BTreeMap::new();

    for i in 0..100 {
        let key = format!("vkey:{i:04}").into_bytes();
        let val = rng.bytes(50_000);
        frozen.insert(key.clone(), val.clone());
        db.write(&[(key, Some(val))]).unwrap();
    }
    let early_tables: Vec<String> = dir_names(&folder.0)
        .into_iter()
        .filter(|n| n.ends_with(".ldb"))
        .collect();
    assert!(!early_tables.is_empty());

    let view = db.view();
    assert_send(&view);

    let mut latest = frozen.clone();
    for round in 0..160 {
        let mut ops = Vec::with_capacity(20);
        for j in 0..20 {
            let key = format!("vkey:{:04}", (round * 7 + j) % 250).into_bytes();
            if (round + j) % 3 == 0 {
                latest.remove(&key);
                ops.push((key, None));
            } else {
                let val = rng.bytes(5_500);
                latest.insert(key.clone(), val.clone());
                ops.push((key, Some(val)));
            }
        }
        db.write(&ops).unwrap();
    }
    db.compact().unwrap();

    let during_view = dir_names(&folder.0);
    for table_file in &early_tables {
        assert!(during_view.contains(table_file), "{table_file}");
    }

    let expected_for_thread = frozen.clone();
    let view = std::thread::spawn(move || {
        assert_eq!(collect_view(&view).unwrap(), expected_for_thread);
        for (k, v) in expected_for_thread.iter().step_by(9) {
            assert_eq!(view.get(k).unwrap().as_ref(), Some(v));
        }
        let lo = b"vkey:0010".to_vec();
        let hi = b"vkey:0040".to_vec();
        let sub: Vec<(Vec<u8>, Vec<u8>)> = expected_for_thread
            .range(lo.clone()..=hi.clone())
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        assert_eq!(view.range(&lo, &hi).unwrap(), sub);
        view
    })
    .join()
    .unwrap();

    drop(view);

    let after_drop = dir_names(&folder.0);
    for table_file in &early_tables {
        assert!(!after_drop.contains(table_file), "{table_file}");
    }
    assert_eq!(collect_view(&db.view()).unwrap(), latest);
}

#[test]
fn second_open_is_refused_while_first_is_alive() {
    let folder = Folder::new("locking");
    let _ = fs::remove_dir_all(&folder.0);
    let mut first = Database::open(&folder.0, 128 * 1024).unwrap();
    first
        .write(&[(b"locked".to_vec(), Some(b"yes".to_vec()))])
        .unwrap();

    assert!(matches!(
        Database::open(&folder.0, 128 * 1024),
        Err(LevelDbError::Locked)
    ));
    assert_eq!(first.get(b"locked").unwrap(), Some(b"yes".to_vec()));

    drop(first);

    let reopened = Database::open(&folder.0, 128 * 1024).unwrap();
    assert_eq!(reopened.get(b"locked").unwrap(), Some(b"yes".to_vec()));
}

#[test]
fn damage_in_table_manifest_or_middle_of_log_is_reported() {
    let table_folder = Folder::new("damage-db-table");
    let _ = fs::remove_dir_all(&table_folder.0);
    let mut db = Database::open(&table_folder.0, 128 * 1024).unwrap();
    db.write(&[
        (b"alpha".to_vec(), Some(vec![b'x'; 1024])),
        (b"omega".to_vec(), Some(vec![b'y'; 1024])),
    ])
    .unwrap();
    db.compact().unwrap();
    drop(db);

    let ldb_name = dir_names(&table_folder.0)
        .into_iter()
        .find(|n| n.ends_with(".ldb"))
        .unwrap();
    let original_ldb = fs::read(table_folder.0.join(&ldb_name)).unwrap();

    let mut bad_data = original_ldb.clone();
    bad_data[12] ^= 0xff;
    table_folder.write(&ldb_name, &bad_data);
    let reopened = Database::open(&table_folder.0, 128 * 1024).unwrap();
    assert!(matches!(
        reopened.get(b"alpha"),
        Err(LevelDbError::Damaged { .. })
    ));
    assert!(matches!(
        reopened.view().visit(|_, _| Ok::<(), LevelDbError>(())),
        Err(LevelDbError::Damaged { .. })
    ));
    assert!(matches!(
        reopened.check(),
        Err(LevelDbError::Damaged { .. })
    ));
    drop(reopened);

    let mut bad_footer = original_ldb.clone();
    let footer_idx = bad_footer.len() - 3;
    bad_footer[footer_idx] ^= 0x01;
    table_folder.write(&ldb_name, &bad_footer);
    let reopened = Database::open(&table_folder.0, 128 * 1024).unwrap();
    assert!(matches!(
        reopened.get(b"alpha"),
        Err(LevelDbError::Damaged { .. })
    ));
    drop(reopened);
    table_folder.write(&ldb_name, &original_ldb);

    let manifest_name = fs::read_to_string(table_folder.0.join("CURRENT"))
        .unwrap()
        .trim()
        .to_owned();
    let original_manifest = fs::read(table_folder.0.join(&manifest_name)).unwrap();
    let mut bad_manifest = original_manifest.clone();
    bad_manifest[10] ^= 0x20;
    table_folder.write(&manifest_name, &bad_manifest);
    assert!(matches!(
        Database::open(&table_folder.0, 128 * 1024),
        Err(LevelDbError::Damaged { .. })
    ));
    table_folder.write(
        &manifest_name,
        &original_manifest[..original_manifest.len() - 5],
    );
    assert!(Database::open(&table_folder.0, 128 * 1024).is_err());

    let log_folder = Folder::new("damage-db-log");
    let _ = fs::remove_dir_all(&log_folder.0);
    let mut db = Database::open(&log_folder.0, 128 * 1024).unwrap();
    for i in 0..6 {
        let key = format!("item:{i}").into_bytes();
        db.write(&[(key, Some(vec![b'z'; 64]))]).unwrap();
    }
    drop(db);
    let log_name = dir_names(&log_folder.0)
        .into_iter()
        .find(|n| n.ends_with(".log"))
        .unwrap();
    let original_log = fs::read(log_folder.0.join(&log_name)).unwrap();

    let mut payload_corrupt = original_log.clone();
    payload_corrupt[20] ^= 0x08;
    log_folder.write(&log_name, &payload_corrupt);
    assert!(matches!(
        Database::open(&log_folder.0, 128 * 1024),
        Err(LevelDbError::Damaged { .. })
    ));

    let mut len_corrupt = original_log;
    len_corrupt[5] ^= 0x40;
    log_folder.write(&log_name, &len_corrupt);
    assert!(matches!(
        Database::open(&log_folder.0, 128 * 1024),
        Err(LevelDbError::Damaged { .. })
    ));
}

#[test]
fn levels_never_overlap_across_merges_and_overlapping_manifest_is_rejected() {
    let folder = Folder::new("level-order");
    let _ = fs::remove_dir_all(&folder.0);
    let mut rng = Rng::new(0xa1b2_c3d4_e5f6_0718);
    let mut db = Database::open(&folder.0, 512 * 1024).unwrap();
    let mut expected = BTreeMap::new();

    for step in 0..380 {
        let mut ops = Vec::with_capacity(12);
        for _ in 0..12 {
            let key = format!("coord:{:04}", rng.up_to(600)).into_bytes();
            let val = rng.bytes(4_200);
            expected.insert(key.clone(), val.clone());
            ops.push((key, Some(val)));
        }
        db.write(&ops).unwrap();
        if step % 60 == 59 {
            db.check().unwrap();
        }
    }
    db.check().unwrap();
    db.compact().unwrap();
    db.check().unwrap();
    assert_eq!(collect_view(&db.view()).unwrap(), expected);
    drop(db);

    let bad = Folder::new("bad-overlap");
    let ikey = |u: &[u8], seq: u64| [u, &(seq << 8 | PUT).to_le_bytes()].concat();
    let add_range = |lvl: u64, num: u64, lo: &[u8], hi: &[u8]| {
        [
            var(7),
            var(lvl),
            var(num),
            var(200),
            prefixed(&ikey(lo, 2)),
            prefixed(&ikey(hi, 1)),
        ]
        .concat()
    };
    bad.manifest(&[add_range(1, 5, b"a", b"m"), add_range(1, 6, b"m", b"z")]);
    bad.write(
        "000005.ldb",
        &table(4, &[&[("a", 2, PUT, "1"), ("m", 1, PUT, "2")]]),
    );
    bad.write(
        "000006.ldb",
        &table(4, &[&[("m", 2, PUT, "3"), ("z", 1, PUT, "4")]]),
    );
    assert!(matches!(
        Database::open(&bad.0, 64 * 1024),
        Err(LevelDbError::Damaged {
            damage: Damage::LevelOrder,
            ..
        })
    ));
}

#[test]
fn a_key_that_two_tables_of_a_level_share_keeps_its_latest_value() {
    let folder = Folder::new("shared-key");
    let inner = |key: &[u8], sequence: u64| [key, &(sequence << 8 | PUT).to_le_bytes()].concat();
    let add = |number: u64, size: u64, first: Vec<u8>, last: Vec<u8>| {
        let numbers = [7, 1, number, size].map(var).concat();
        [numbers, prefixed(&first), prefixed(&last)].concat()
    };
    folder.manifest(&[
        add(5, 11 * 1024 * 1024, inner(b"a", 1), inner(b"m", 5)),
        add(6, 1_000, inner(b"m", 3), inner(b"z", 1)),
    ]);
    folder.write(
        "000005.ldb",
        &table(4, &[&[("a", 1, PUT, "first"), ("m", 5, PUT, "new")]]),
    );
    folder.write(
        "000006.ldb",
        &table(4, &[&[("m", 3, PUT, "old"), ("z", 1, PUT, "last")]]),
    );
    for _ in 0..3 {
        let mut database = Database::open(&folder.0, 64 * 1024).unwrap();
        assert_eq!(database.get(b"m").unwrap(), Some(b"new".to_vec()));
        assert_eq!(database.range(b"a", b"z").unwrap().len(), 3);
        database.compact().unwrap();
        assert_eq!(database.get(b"m").unwrap(), Some(b"new".to_vec()));
    }
}

#[test]
fn a_deleted_key_stays_deleted_when_only_one_of_its_tables_is_merged() {
    let folder = Folder::new("shared-deletion");
    let inner = |key: &[u8], sequence: u64, kind: u64| {
        [key, &(sequence << 8 | kind).to_le_bytes()].concat()
    };
    let add = |level: u64, number: u64, size: u64, first: Vec<u8>, last: Vec<u8>| {
        let numbers = [7, level, number, size].map(var).concat();
        [numbers, prefixed(&first), prefixed(&last)].concat()
    };
    folder.manifest(&[
        add(
            1,
            4,
            11 * 1024 * 1024,
            inner(b"b", 9, PUT),
            inner(b"c", 8, PUT),
        ),
        add(2, 5, 1_000, inner(b"a", 1, PUT), inner(b"m", 5, DELETE)),
        add(2, 6, 1_000, inner(b"m", 3, PUT), inner(b"z", 1, PUT)),
    ]);
    folder.write(
        "000004.ldb",
        &table(4, &[&[("b", 9, PUT, "new"), ("c", 8, PUT, "new")]]),
    );
    folder.write(
        "000005.ldb",
        &table(4, &[&[("a", 1, PUT, "first"), ("m", 5, DELETE, "")]]),
    );
    folder.write(
        "000006.ldb",
        &table(4, &[&[("m", 3, PUT, "old"), ("z", 1, PUT, "last")]]),
    );
    for _ in 0..3 {
        let mut database = Database::open(&folder.0, 64 * 1024).unwrap();
        assert_eq!(database.get(b"m").unwrap(), None);
        database.write(&[(b"b".to_vec(), None)]).unwrap();
        drop(database);
        let database = Database::open(&folder.0, 64 * 1024).unwrap();
        assert_eq!(database.get(b"m").unwrap(), None);
        assert_eq!(database.get(b"z").unwrap(), Some(b"last".to_vec()));
    }
}

#[test]
fn a_world_without_file_numbers_left_is_refused_and_not_touched() {
    let folder = Folder::new("last-number");
    folder.manifest(&[[var(3), var(u64::MAX)].concat()]);
    let before = std::fs::read_dir(&folder.0).unwrap().count();
    assert!(matches!(
        Database::open(&folder.0, 64 * 1024),
        Err(LevelDbError::NoFileNumbers)
    ));
    let after = std::fs::read_dir(&folder.0).unwrap().count();
    assert!(after <= before + 1);
}

fn take_var(bytes: &mut &[u8]) -> u64 {
    let length = bytes.iter().position(|byte| byte & 0x80 == 0).unwrap() + 1;
    let (number, rest) = bytes.split_at(length);
    *bytes = rest;
    let digits = number.iter().rev();
    digits.fold(0, |value, byte| value << 7 | u64::from(byte & 0x7f))
}

fn skip_prefixed(bytes: &mut &[u8]) {
    let length = usize::try_from(take_var(bytes)).unwrap();
    *bytes = &bytes[length..];
}

fn last_sequence(manifest: &[u8]) -> u64 {
    let mut last = 0;
    let mut rest = manifest;
    while let Some((header, after)) = rest.split_at_checked(7) {
        let length = usize::from(u16::from_le_bytes([header[4], header[5]]));
        let mut edit = &after[..length];
        rest = &after[length..];
        while !edit.is_empty() {
            match take_var(&mut edit) {
                1 => skip_prefixed(&mut edit),
                4 => last = take_var(&mut edit),
                5 => {
                    take_var(&mut edit);
                    skip_prefixed(&mut edit);
                }
                6 => {
                    take_var(&mut edit);
                    take_var(&mut edit);
                }
                7 => {
                    for _ in 0..3 {
                        take_var(&mut edit);
                    }
                    skip_prefixed(&mut edit);
                    skip_prefixed(&mut edit);
                }
                _ => {
                    take_var(&mut edit);
                }
            }
        }
    }
    last
}

#[test]
fn the_manifest_never_counts_writes_that_are_only_in_the_log() {
    let folder = Folder::new("sequence");
    let mut rng = Rng::new(31);
    let mut database = Database::open(&folder.0, 64 * 1024).unwrap();
    for number in 0..1_500_u32 {
        let key = (number % 700).to_be_bytes().to_vec();
        database.write(&[(key, Some(rng.bytes(20_000)))]).unwrap();
    }
    drop(database);
    let names = dir_names(&folder.0);
    let newest = |is_wanted: fn(&&String) -> bool| {
        let name = names.iter().filter(is_wanted).max().unwrap();
        fs::read(folder.0.join(name)).unwrap()
    };
    let manifest = newest(|name| name.starts_with("MANIFEST-"));
    let log = newest(|name| name.ends_with(".log"));
    let first_in_log = u64::from_le_bytes(log[7..15].try_into().unwrap());
    assert_eq!(last_sequence(&manifest) + 1, first_in_log);
}
