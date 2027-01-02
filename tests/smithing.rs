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
