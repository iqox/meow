use bytes::BytesMut;
use meow_gameplay::crafting;
use meow_player::{Control, Module, Modules, PlayerId};
use meow_protocol::{
    CONTAINER_TYPE_SMITHING_TABLE, Enchantment, GameMode, GamePacket, ItemStack, StackAction,
};
use meow_testing::{GROUND, TestServer};

const TABLE: [i32; 3] = [2, GROUND + 1, 0];
const TAKEN: u8 = 30;

struct Kit([&'static str; 3]);

impl Module for Kit {
    type Player = ();

    fn joined(&mut self, level: &mut Control<'_, Self>, id: PlayerId) {
        let items = self.0.map(|name| level.item(name, 1).unwrap());
        if let Some(mut player) = level.player(id) {
            for (slot, item) in items.into_iter().enumerate() {
                let item = match slot {
                    0 => item.enchanted(Enchantment::Unbreaking, 3).with_damage(7),
                    _ => item,
                };
                player.set_item(slot, Some(item));
            }
        }
    }
}

fn at_the_table(items: [&'static str; 3]) -> (TestServer, PlayerId) {
    let modules = Modules::default()
        .with(crafting::module)
        .with(move || Kit(items));
    let mut server = TestServer::with_modules(GameMode::Survival, &modules).unwrap();
    server.start();
    let id = server.join("Ana");
    server.tick();
    let [x, y, z] = TABLE;
    server.console(&format!("fill {x} {y} {z} {x} {y} {z} smithing_table"));
    server.packets(id);
    server.click_block(id, TABLE);
    assert!(server.packets(id).iter().any(|packet| {
        matches!(packet, GamePacket::ContainerOpen(open)
            if open.container_type == CONTAINER_TYPE_SMITHING_TABLE)
    }));
    for cell in 0..3 {
        let place = StackAction::Place {
            count: 1,
            source: server.inventory_slot(id, cell),
            destination: server.grid_slot(id, cell),
        };
        assert!(server.move_items(id, vec![place]));
    }
    (server, id)
}

fn recipe_of(server: &mut TestServer, name: &str) -> u32 {
    let book = server.level().recipes().packet();
    let mut recipes = book.smithing.iter();
    recipes
        .find(|recipe| recipe.name == name)
        .unwrap()
        .network_id
}

fn smith(server: &mut TestServer, id: PlayerId, recipe_id: u32, times: u8, cells: u8) -> bool {
    let mut actions = vec![
        StackAction::CraftRecipe { recipe_id, times },
        StackAction::CraftResultsDeprecated,
    ];
    actions.extend((0..cells).map(|cell| StackAction::Consume {
        count: 1,
        source: server.grid_slot(id, cell),
    }));
    actions.push(StackAction::Take {
        count: 1,
        source: TestServer::created_slot(),
        destination: server.inventory_slot(id, TAKEN),
    });
    server.move_items(id, actions)
}

fn taken(server: &TestServer, id: PlayerId) -> Option<ItemStack> {
    let inventory = server.player(id)?.inventory();
    inventory.slot(TAKEN.into()).cloned()
}

const UPGRADE: [&str; 3] = [
    "diamond_sword",
    "netherite_ingot",
    "netherite_upgrade_smithing_template",
];

#[test]
fn a_diamond_piece_becomes_netherite_and_keeps_its_data() {
    let (mut server, id) = at_the_table(UPGRADE);
    let laid = server.player(id).unwrap().inventory().grid()[0]
        .stack
        .clone();
    assert!(laid.nbt.is_some());
    let recipe = recipe_of(&mut server, "smithing_netherite_sword");
    assert!(smith(&mut server, id, recipe, 1, 3));
    let made = taken(&server, id).unwrap();
    assert_eq!(
        server.level().item_name(&made),
        Some("minecraft:netherite_sword")
    );
    assert_eq!((made.count, &made.nbt), (1, &laid.nbt));
    let grid = server.player(id).unwrap().inventory().grid();
    assert!(grid.iter().all(|cell| cell.stack.count == 0));
    assert!(!smith(&mut server, id, recipe, 1, 3));
}

#[test]
fn the_wrong_pieces_or_a_partial_payment_make_nothing() {
    let (mut server, id) = at_the_table(UPGRADE);
    let sword = recipe_of(&mut server, "smithing_netherite_sword");
    let axe = recipe_of(&mut server, "smithing_netherite_axe");
    assert!(!smith(&mut server, id, axe, 1, 3));
    assert!(!smith(&mut server, id, sword, 1, 2));
    assert!(!smith(&mut server, id, sword, 2, 3));
    assert!(!smith(&mut server, id, 1, 1, 3));
    assert!(taken(&server, id).is_none());

    let (mut server, id) = at_the_table([UPGRADE[0], UPGRADE[2], UPGRADE[1]]);
    assert!(!smith(&mut server, id, sword, 1, 3));
    assert!(taken(&server, id).is_none());
}

const TRIM: [&str; 3] = [
    "iron_helmet",
    "redstone",
    "coast_armor_trim_smithing_template",
];
const TRIM_RECIPE: &str = "minecraft:smithing_armor_trim";

#[test]
fn armour_gets_a_trim_and_keeps_its_enchantments() {
    let (mut server, id) = at_the_table(TRIM);
    let recipe = recipe_of(&mut server, TRIM_RECIPE);
    assert!(smith(&mut server, id, recipe, 1, 3));
    let made = taken(&server, id).unwrap();
    assert_eq!(
        server.level().item_name(&made),
        Some("minecraft:iron_helmet")
    );
    assert_eq!(made.enchantment_level(Enchantment::Unbreaking), 3);
    let trim = made.nbt.as_ref().unwrap().get("Trim").unwrap().clone();
    let value = |key| trim.get(key).and_then(|value| value.as_str());
    assert_eq!(value("Material"), Some("redstone"));
    assert_eq!(value("Pattern"), Some("coast"));
}

#[test]
fn swords_get_no_trim_and_a_repeated_trim_is_not_paid_twice() {
    let (mut server, id) = at_the_table(["iron_sword", TRIM[1], TRIM[2]]);
    let recipe = recipe_of(&mut server, TRIM_RECIPE);
    assert!(!smith(&mut server, id, recipe, 1, 3));

    let (mut server, id) = at_the_table(TRIM);
    assert!(smith(&mut server, id, recipe, 1, 3));
    for item in [TRIM[1], TRIM[2]] {
        server.console(&format!("give Ana {item}"));
    }
    for (from, cell) in [(TAKEN, 0), (0, 1), (1, 2)] {
        let place = StackAction::Place {
            count: 1,
            source: server.inventory_slot(id, from),
            destination: server.grid_slot(id, cell),
        };
        assert!(server.move_items(id, vec![place]));
    }
    assert!(!smith(&mut server, id, recipe, 1, 3));
}

#[test]
fn players_learn_the_trims_when_they_join() {
    let mut out = BytesMut::new();
    GamePacket::TrimData.encode(&mut out).unwrap();
    let text = String::from_utf8_lossy(&out);
    assert!(text.contains("minecraft:bolt_armor_trim_smithing_template\u{4}bolt"));
    assert!(text.contains("\u{8}amethyst\u{3}\u{a7}u\u{18}minecraft:amethyst_shard"));
}
