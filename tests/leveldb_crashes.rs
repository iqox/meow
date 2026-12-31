use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use meow_leveldb::Database;

const CACHE_BYTES: usize = 1024 * 1024;

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("meow-crash-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        Self(path)
    }

    fn newest(&self, is_wanted: impl Fn(&str) -> bool) -> PathBuf {
        let mut names: Vec<String> = fs::read_dir(&self.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| is_wanted(name))
            .collect();
        names.sort();
        self.0.join(names.pop().unwrap())
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn is_log(name: &str) -> bool {
    name.ends_with(".log")
}

fn is_manifest(name: &str) -> bool {
    name.starts_with("MANIFEST-")
}

fn filled(folder: &Path, writes: u32) {
    let mut database = Database::open(folder, CACHE_BYTES).unwrap();
    for number in 0..writes {
        write(&mut database, number);
    }
}

fn write(database: &mut Database, number: u32) {
    let key = format!("key{number:04}").into_bytes();
    database.write(&[(key, Some(vec![7; 900]))]).unwrap();
}

fn count(folder: &Path) -> usize {
    let database = Database::open(folder, CACHE_BYTES).unwrap();
    database.check().unwrap();
    database.range(b"", b"zzz").unwrap().len()
}

fn append(path: &Path, bytes: &[u8]) {
    let mut file = OpenOptions::new().append(true).open(path).unwrap();
    file.write_all(bytes).unwrap();
}

#[test]
fn zeros_that_a_power_cut_leaves_at_the_end_of_the_log_are_ignored() {
    for zeros in [1, 6, 7, 8, 500, 40_000, 100_000] {
        let folder = Folder::new("zeros");
        filled(&folder.0, 50);
        append(&folder.newest(is_log), &vec![0; zeros]);
        assert_eq!(count(&folder.0), 50, "{zeros}");
    }
}

#[test]
fn a_last_write_that_reached_the_disk_in_pieces_is_ignored() {
    for lost in [0..4_096, 4_096..8_192, 30_000..70_000, 90_000..100_000] {
        let folder = Folder::new("pieces");
        {
            let mut database = Database::open(&folder.0, CACHE_BYTES).unwrap();
            for number in 0..20 {
                write(&mut database, number);
            }
            let log = folder.newest(is_log);
            let start = usize::try_from(fs::metadata(&log).unwrap().len()).unwrap();
            database
                .write(&[(b"large".to_vec(), Some(vec![9; 100_000]))])
                .unwrap();
            drop(database);
            let mut bytes = fs::read(&log).unwrap();
            bytes[start + lost.start..start + lost.end].fill(0);
            fs::write(&log, bytes).unwrap();
        }
        assert_eq!(count(&folder.0), 20, "{lost:?}");
    }
}

#[test]
fn damage_before_a_later_write_is_reported() {
    let folder = Folder::new("middle");
    filled(&folder.0, 60);
    let log = folder.newest(is_log);
    let mut bytes = fs::read(&log).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 0x55;
    fs::write(&log, bytes).unwrap();
    assert!(Database::open(&folder.0, CACHE_BYTES).is_err());
}

#[test]
fn an_unfinished_last_record_of_the_manifest_is_ignored() {
    let folder = Folder::new("manifest");
    filled(&folder.0, 30);
    for tail in [&[0_u8; 3][..], &[0; 300], &[1, 2, 3, 4, 90, 0, 1, 5, 5]] {
        append(&folder.newest(is_manifest), tail);
        assert_eq!(count(&folder.0), 30, "{tail:?}");
    }
}

#[test]
fn a_first_start_that_was_interrupted_starts_again() {
    let folder = Folder::new("first");
    fs::create_dir_all(&folder.0).unwrap();
    fs::write(folder.0.join("000002.log"), b"").unwrap();
    fs::write(folder.0.join("MANIFEST-000001"), b"abc").unwrap();
    fs::write(folder.0.join("000001.dbtmp"), b"MANI").unwrap();
    filled(&folder.0, 5);
    assert_eq!(count(&folder.0), 5);
}

#[test]
fn records_without_the_file_that_names_them_are_never_replaced() {
    let folder = Folder::new("lost");
    filled(&folder.0, 5);
    fs::remove_file(folder.0.join("CURRENT")).unwrap();
    append(&folder.newest(is_log), b"something");
    assert!(Database::open(&folder.0, CACHE_BYTES).is_err());
}

#[test]
fn the_largest_value_can_be_read_again() {
    let folder = Folder::new("largest");
    let mut value = vec![0_u8; meow_leveldb::MAX_VALUE_BYTES];
    let mut state = 1_u32;
    for byte in &mut value {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *byte = (state >> 24) as u8;
    }
    let mut database = Database::open(&folder.0, CACHE_BYTES).unwrap();
    let small = (b"a".to_vec(), Some(vec![1; 100_000]));
    database
        .write(&[small, (b"b".to_vec(), Some(value.clone()))])
        .unwrap();
    database.compact().unwrap();
    drop(database);
    let database = Database::open(&folder.0, CACHE_BYTES).unwrap();
    assert!(database.get(b"b").unwrap() == Some(value));
}
