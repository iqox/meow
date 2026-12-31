use std::cell::Cell;
use std::sync::Arc;

use meow_player::{Control, Module, Modules, Note, PlayerId, Setup, SetupError};
use meow_protocol::{GameMode, GamePacket};
use meow_testing::TestServer;

const WRONG_PRICE: u32 = 0;

thread_local! {
    static WRITTEN: Cell<u32> = const { Cell::new(5) };
}

struct Price(u32);

#[derive(Default)]
struct Shop {
    price: Option<Arc<Price>>,
}

impl Module for Shop {
    type Player = ();

    fn prepare(setup: &mut Setup) -> Result<(), SetupError> {
        setup.options_from(read_price)
    }

    fn started(&mut self, level: &mut Control<'_, Self>) {
        self.price = level.options();
        if !level.name().is_default() {
            level.notify("world", self.price.clone());
        }
    }

    fn reloaded(&mut self, level: &mut Control<'_, Self>) {
        self.price = level.options();
        level.broadcast(self.sign());
    }

    fn joined(&mut self, level: &mut Control<'_, Self>, id: PlayerId) {
        level.tell(id, self.sign());
    }

    fn heard(&mut self, level: &mut Control<'_, Self>, note: &Note) {
        if let (Some(Some(theirs)), Some(ours)) = (note.read::<Option<Arc<Price>>>(), &self.price) {
            level.broadcast(format!("shared: {}", Arc::ptr_eq(theirs, ours)));
        }
    }
}

impl Shop {
    fn sign(&self) -> String {
        let price = self.price.as_ref().map(|price| price.0);
        format!("price {price:?}")
    }
}

fn read_price() -> Result<Price, SetupError> {
    match WRITTEN.get() {
        WRONG_PRICE => Err("the price is wrong".into()),
        price => Ok(Price(price)),
    }
}

fn server() -> TestServer {
    let modules = Modules::default().with(Shop::default);
    let mut server = TestServer::with_modules(GameMode::Survival, &modules).unwrap();
    server.start();
    server
}

fn told(server: &mut TestServer, id: PlayerId) -> String {
    let packets = server.packets(id).into_iter();
    let texts = packets.filter(|packet| matches!(packet, GamePacket::Text(_)));
    texts.map(|text| format!("{text:?}")).collect()
}

#[test]
fn every_world_reads_the_same_copy_and_hears_of_a_reload() {
    let mut server = server();
    let ana = server.join("Ana");
    assert!(told(&mut server, ana).contains("price Some(5)"));
    let added = server.add_world_with("arena", GameMode::Survival, |level| {
        Modules::default().with(Shop::default).install_in(level)
    });
    assert!(added.is_ok());
    server.start();
    server.tick();
    assert!(told(&mut server, ana).contains("shared: true"));

    server.console("world tp arena Ana");
    server.ticks(5);
    drop(told(&mut server, ana));
    WRITTEN.set(9);
    server.reload_options().unwrap();
    server.tick();
    assert!(told(&mut server, ana).contains("price Some(9)"));
}

#[test]
fn a_mistake_changes_nothing_and_says_what_it_is() {
    let mut server = server();
    let ana = server.join("Ana");
    drop(told(&mut server, ana));
    WRITTEN.set(WRONG_PRICE);
    let reason = server.reload_options().err().map(|err| err.to_string());
    assert_eq!(reason.as_deref(), Some("the price is wrong"));
    server.tick();
    assert_eq!(told(&mut server, ana), "");
    let luis = server.join("Luis");
    assert!(told(&mut server, luis).contains("price Some(5)"));
}

#[test]
fn a_type_of_options_has_one_owner() {
    let mut setup = Setup::default();
    assert!(setup.options_from(read_price).is_ok());
    assert!(setup.options_from(read_price).is_err());
}
