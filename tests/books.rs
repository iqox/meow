use std::sync::Arc;

use bytes::BytesMut;
use meow_nbt::NbtTag;
use meow_player::{Control, Module, PlayerId};
use meow_protocol::{
    BookChange, BookEdit, CONTAINER_TYPE_LECTERN, GameMode, GamePacket, ItemStack, MAX_BOOK_PAGES,
    MAX_PAGE_CHARACTERS, PageTurn,
};
use meow_testing::TestServer;
use meow_world::visible_block_data;

fn writer() -> (TestServer, PlayerId) {
    let Ok(mut server) = TestServer::new(GameMode::Survival) else {
        unreachable!("the game data is valid");
    };
    server.start();
    let ana = server.join("Ana");
    assert!(server.hold(ana, "writable_book", 1));
    server.ticks(2);
    (server, ana)
}

fn edit(server: &mut TestServer, id: PlayerId, change: BookChange) {
    server.send(id, GamePacket::BookEdit(BookEdit { slot: 0, change }));
    server.ticks(1);
}

fn replace(page: i32, text: &str) -> BookChange {
    BookChange::Replace {
        page,
        text: text.to_owned(),
    }
}

fn add(page: i32, text: &str) -> BookChange {
    BookChange::Add {
        page,
        text: text.to_owned(),
    }
}

fn pages(server: &TestServer, id: PlayerId) -> Vec<String> {
    let held = server.player(id).unwrap().inventory().held().unwrap();
    let pages = held.nbt.as_deref().and_then(|nbt| nbt.get("pages"));
    let pages = pages.and_then(NbtTag::as_list).into_iter().flatten();
    let text = pages.map(|page| page.get("text").and_then(NbtTag::as_str).unwrap());
    text.map(str::to_owned).collect()
}

fn field(server: &TestServer, id: PlayerId, name: &str) -> Option<NbtTag> {
    let held = server.player(id)?.inventory().held()?;
    held.nbt.as_deref()?.get(name).cloned()
}

#[test]
fn a_book_keeps_every_kind_of_change() {
    let (mut server, ana) = writer();
    for (change, left) in [
        (replace(0, "one"), vec!["one"]),
        (replace(2, "three\nlines"), vec!["one", "", "three\nlines"]),
        (add(1, "two"), vec!["one", "two", "", "three\nlines"]),
        (
            BookChange::Delete { page: 2 },
            vec!["one", "two", "three\nlines"],
        ),
        (
            BookChange::Swap { pages: [0, 1] },
            vec!["two", "one", "three\nlines"],
        ),
        (
            BookChange::Delete { page: 7 },
            vec!["two", "one", "three\nlines"],
        ),
        (replace(1, "o\u{7}ne!"), vec!["two", "one!", "three\nlines"]),
    ] {
        edit(&mut server, ana, change);
        assert_eq!(pages(&server, ana), left);
    }
}

#[test]
fn a_signed_book_has_the_real_author_and_cannot_change() {
    let (mut server, ana) = writer();
    edit(&mut server, ana, replace(0, "mine"));
    let sign = |title: &str| BookChange::Sign {
        title: title.to_owned(),
        author: "Notch".to_owned(),
    };
    edit(&mut server, ana, sign("Diary"));
    edit(&mut server, ana, replace(0, "changed"));
    edit(&mut server, ana, sign("Other"));
    let level = server.level();
    let held = server.player(ana).unwrap().inventory().held().unwrap();
    assert_eq!(level.item_name(held), Some("minecraft:written_book"));
    assert_eq!(pages(&server, ana), ["mine"]);
    let text = |text: &str| Some(NbtTag::String(text.to_owned()));
    assert_eq!(field(&server, ana, "title"), text("Diary"));
    assert_eq!(field(&server, ana, "author"), text("Ana"));
}

#[test]
fn hostile_books_stay_small_and_others_never_receive_the_pages() {
    let (mut server, ana) = writer();
    let bea = server.join("Bea");
    server.ticks(20);
    server.packets(bea);
    let last = i32::from(MAX_BOOK_PAGES);
    for change in [
        replace(-1, "no"),
        replace(last, "no"),
        add(i32::MAX, "no"),
        BookChange::Swap {
            pages: [0, i32::MIN],
        },
        replace(0, &"a".repeat(MAX_PAGE_CHARACTERS + 1)),
    ] {
        edit(&mut server, ana, change);
        assert!(pages(&server, ana).is_empty());
    }
    for page in 0..last {
        edit(
            &mut server,
            ana,
            replace(page, &"\u{4e16}".repeat(MAX_PAGE_CHARACTERS)),
        );
    }
    let size: usize = pages(&server, ana).iter().map(String::len).sum();
    assert!((8 * 1024..=16 * 1024).contains(&size), "{size}");
    edit(&mut server, ana, add(0, "one more"));
    assert!(pages(&server, ana).len() <= usize::from(MAX_BOOK_PAGES));

    server.console("give Ana stone");
    server.select(ana, 1);
    server.ticks(2);
    server.select(ana, 0);
    server.ticks(5);
    let seen = server.packets(bea);
    let mut held = seen.iter().filter_map(|packet| match packet {
        GamePacket::HeldItemUpdate(update) => Some(&update.item.stack),
        _ => None,
    });
    assert!(held.clone().count() > 0);
    assert!(held.all(|stack| stack.nbt.is_none()));
}

#[test]
fn book_edits_match_the_wire_and_are_bounded() {
    let decoded = |bytes: &[u8]| {
        let mut packet = vec![97];
        packet.extend_from_slice(bytes);
        GamePacket::decode(&packet).ok()
    };
    let packet = |change| Some(GamePacket::BookEdit(BookEdit { slot: 2, change }));
    assert_eq!(
        decoded(&[4, 0, 2, 2, b'H', b'i', 0]),
        packet(replace(1, "Hi"))
    );
    assert_eq!(decoded(&[4, 1, 2, 1, b'A', 0]), packet(add(1, "A")));
    assert_eq!(decoded(&[4, 2, 6]), packet(BookChange::Delete { page: 3 }));
    assert_eq!(
        decoded(&[4, 3, 0, 2]),
        packet(BookChange::Swap { pages: [0, 1] })
    );
    let sign = BookChange::Sign {
        title: "T".to_owned(),
        author: "A".to_owned(),
    };
    assert_eq!(decoded(&[4, 4, 1, b'T', 1, b'A', 0]), packet(sign.clone()));
    let mut bytes = BytesMut::new();
    assert!(packet(sign).unwrap().encode(&mut bytes).is_ok());
    assert_eq!(&bytes[..], [97, 4, 4, 1, b'T', 1, b'A', 0]);
    assert_eq!(decoded(&[4, 5, 0]), None);
    assert_eq!(decoded(&[4, 0, 2, 255, 255, 3]), None);
}

const LECTERN: [i32; 3] = [2, 64, 0];

fn lectern(server: &TestServer, name: &str) -> Option<NbtTag> {
    let data = server.level().world().block_data(LECTERN)?;
    data.get(name).cloned()
}

fn turn(server: &mut TestServer, id: PlayerId, page: u8) {
    let turn = PageTurn {
        page,
        pages: 3,
        position: LECTERN,
    };
    server.send(id, GamePacket::PageTurn(turn));
    server.ticks(8);
}

#[test]
fn a_lectern_holds_a_book_for_everyone_and_gives_it_back() {
    let (mut server, ana) = writer();
    let bea = server.join("Bea");
    edit(&mut server, ana, replace(2, "the end"));
    server.console("fill 2 64 0 2 64 0 lectern");
    server.ticks(5);
    server.packets(bea);

    server.click_block(ana, LECTERN);
    server.ticks(5);
    assert!(server.player(ana).unwrap().inventory().held().is_none());
    assert_eq!(lectern(&server, "hasBook"), Some(NbtTag::Byte(1)));
    assert_eq!(lectern(&server, "totalPages"), Some(NbtTag::Int(3)));
    assert!(server.packets(bea).iter().any(|packet| matches!(
        packet,
        GamePacket::BlockActorData(data)
            if data.position == LECTERN && data.data.get("book").is_some()
    )));

    server.click_block(bea, LECTERN);
    server.ticks(5);
    assert!(server.packets(bea).iter().any(|packet| matches!(
        packet,
        GamePacket::ContainerOpen(open)
            if open.container_type == CONTAINER_TYPE_LECTERN && open.position == LECTERN
    )));
    for (asked, page) in [(2, 2), (3, 2), (u8::MAX, 2), (0, 0), (1, 1)] {
        turn(&mut server, bea, asked);
        assert_eq!(lectern(&server, "page"), Some(NbtTag::Int(page)));
    }

    server.break_block(bea, LECTERN);
    server.ticks(2);
    assert_eq!(lectern(&server, "hasBook"), Some(NbtTag::Byte(0)));
    assert_eq!(lectern(&server, "book"), None);
    assert_eq!(server.block_at(LECTERN), Some("minecraft:lectern"));
    turn(&mut server, bea, 2);
    assert_eq!(lectern(&server, "page"), Some(NbtTag::Int(0)));
    server.ticks(40);
    server.walk_to(bea, [3.5, 64.0, 1.5]);
    server.ticks(20);
    let has_book = |id| {
        let player = server.player(id).unwrap();
        let inventory = player.inventory();
        (0..36).any(|slot| {
            inventory.slot(slot).is_some_and(|item| {
                server.level().item_name(item) == Some("minecraft:writable_book")
                    && item.nbt.is_some()
            })
        })
    };
    assert!(has_book(bea));
    assert!(!has_book(ana));
}

#[test]
fn page_turns_match_the_wire() {
    let packet = GamePacket::PageTurn(PageTurn {
        page: 2,
        pages: 9,
        position: [1, 64, -1],
    });
    let mut bytes = BytesMut::new();
    assert!(packet.encode(&mut bytes).is_ok());
    assert_eq!(&bytes[..], [125, 2, 9, 2, 128, 1, 1]);
    assert_eq!(GamePacket::decode(&bytes), Ok(packet));
}

struct Give(PlayerId, ItemStack);

impl Module for Give {
    type Player = ();

    fn started(&mut self, level: &mut Control<'_, Self>) {
        if let Some(mut player) = level.player(self.0) {
            for slot in 0..36 {
                player.set_item(slot, Some(self.1.clone()));
            }
        }
    }
}

fn fields(fields: Vec<(&str, NbtTag)>) -> NbtTag {
    let named = fields
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value));
    NbtTag::Compound(named.collect())
}

fn book(slot: i8) -> NbtTag {
    let page = fields(vec![("text", NbtTag::String("secret".repeat(80)))]);
    let details = vec![
        ("title", NbtTag::String("Diary".to_owned())),
        ("pages", NbtTag::List(vec![page; 30])),
    ];
    fields(vec![
        ("Name", NbtTag::String("minecraft:written_book".to_owned())),
        ("Count", NbtTag::Byte(1)),
        ("Damage", NbtTag::Short(0)),
        ("Slot", NbtTag::Byte(slot)),
        ("tag", fields(details)),
    ])
}

fn is_readable(bytes: &[u8]) -> [bool; 2] {
    [&b"Diary"[..], &b"secret"[..]].map(|text| bytes.windows(text.len()).any(|part| part == text))
}

#[test]
fn boxes_full_of_books_keep_the_pages_without_sending_them() {
    let (mut server, ana) = writer();
    let bea = server.join("Bea");
    server.ticks(20);
    let books = fields(vec![("Items", NbtTag::List((0..27).map(book).collect()))]);
    let full = ItemStack {
        nbt: Some(Arc::new(books)),
        ..server.level().item("undyed_shulker_box", 1).unwrap()
    };
    assert_eq!(server.level_mut().install(Give(ana, full.clone())), Ok(()));
    for id in [ana, bea] {
        server.packets(id);
    }
    server.start();
    server.ticks(5);
    let held = server.player(ana).unwrap().inventory().held();
    assert_eq!(held, Some(&full));
    for (id, sees) in [(ana, [true, false]), (bea, [false, false])] {
        let mut sent = BytesMut::new();
        for packet in server.packets(id) {
            let mut bytes = BytesMut::new();
            assert_eq!(packet.encode(&mut bytes), Ok(()));
            sent.extend_from_slice(&bytes);
        }
        assert!(sent.len() < 256 * 1024, "{}", sent.len());
        assert_eq!(is_readable(&sent), sees);
    }
}

#[test]
fn framed_and_shelved_books_hide_their_pages() {
    for (id, holder, item) in [
        ("ItemFrame", "Item", book(0)),
        ("Shelf", "Items", NbtTag::List(vec![book(0), book(1)])),
    ] {
        let id = NbtTag::String(id.to_owned());
        let shown = visible_block_data(&fields(vec![("id", id), (holder, item)]));
        let shown = format!("{shown:?}");
        assert!(
            shown.contains("Diary") && !shown.contains("secret"),
            "{shown}"
        );
    }
}

#[test]
fn pages_of_many_lecterns_share_one_pause() {
    let (mut server, ana) = writer();
    let bea = server.join("Bea");
    for page in 0..50 {
        edit(&mut server, ana, replace(page, &"word ".repeat(66)));
    }
    let book = server.player(ana).unwrap().inventory().held().cloned();
    assert_eq!(server.level_mut().install(Give(ana, book.unwrap())), Ok(()));
    server.start();
    server.console("fill 2 64 0 2 64 3 lectern");
    server.ticks(5);
    let lecterns = [0, 1, 2, 3].map(|z| [2, 64, z]);
    for (slot, position) in (0..).zip(lecterns) {
        server.select(ana, slot);
        server.click_block(ana, position);
        server.ticks(5);
    }
    server.packets(bea);
    for page in 0..20 {
        for position in lecterns {
            let pages = 50;
            let page = page % 2 + 1;
            server.send(
                ana,
                GamePacket::PageTurn(PageTurn {
                    page,
                    pages,
                    position,
                }),
            );
        }
        server.tick();
    }
    let (mut turns, mut size) = (0, 0);
    for packet in server.packets(bea) {
        if matches!(packet, GamePacket::BlockActorData(_)) {
            let mut bytes = BytesMut::new();
            assert_eq!(packet.encode(&mut bytes), Ok(()));
            turns += 1;
            size += bytes.len();
        }
    }
    assert!((1..=4).contains(&turns), "{turns} page turns, {size} bytes");
}
