use std::cell::RefCell;
use std::collections::BTreeMap;

use xo_contract::{MenuButton, MenuData, Order, PlayerNumber};

use crate::player::Player;
use crate::state::with_state;
use crate::wire::order;

pub(crate) type Work = Box<dyn FnOnce(Player)>;
pub(crate) type ChestWork = Box<dyn FnMut(Player)>;

pub trait Action<Kind>: 'static {
    fn run(self, player: Player);
}

impl<F: FnOnce(Player) + 'static> Action<()> for F {
    fn run(self, player: Player) {
        self(player);
    }
}

impl<S: Default + 'static, F: FnOnce(Player, &mut S) + 'static> Action<(S,)> for F {
    fn run(self, player: Player) {
        with_state(|state: &mut S| self(player, state));
    }
}

pub(crate) enum OpenKind {
    Form(Vec<Work>),
    Chest(BTreeMap<u8, ChestWork>),
}

struct OpenMenu {
    id: u32,
    kind: OpenKind,
}

#[derive(Default)]
struct Menus {
    last: u32,
    open: BTreeMap<PlayerNumber, OpenMenu>,
}

thread_local! {
    static MENUS: RefCell<Menus> = RefCell::default();
}

pub struct Menu {
    title: String,
    text: String,
    buttons: Vec<(MenuButton, Work)>,
}

impl Menu {
    #[must_use]
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            text: String::new(),
            buttons: Vec::new(),
        }
    }

    #[must_use]
    pub fn text(mut self, text: impl Into<String>) -> Self {
        self.text = text.into();
        self
    }

    #[must_use]
    pub fn button<Kind>(mut self, text: impl Into<String>, action: impl Action<Kind>) -> Self {
        let button = MenuButton {
            text: text.into(),
            image: None,
        };
        self.buttons
            .push((button, Box::new(move |player| action.run(player))));
        self
    }

    #[must_use]
    pub fn button_with_image<Kind>(
        mut self,
        text: impl Into<String>,
        image: impl Into<String>,
        action: impl Action<Kind>,
    ) -> Self {
        let button = MenuButton {
            text: text.into(),
            image: Some(image.into()),
        };
        self.buttons
            .push((button, Box::new(move |player| action.run(player))));
        self
    }
}

pub(crate) fn open(player: Player, kind: OpenKind) -> u32 {
    MENUS.with_borrow_mut(|menus| {
        menus.last = menus.last.wrapping_add(1);
        let id = menus.last;
        menus.open.insert(player.0, OpenMenu { id, kind });
        id
    })
}

pub(crate) fn show(player: Player, menu: Menu) {
    let (buttons, works): (Vec<MenuButton>, Vec<Work>) = menu.buttons.into_iter().unzip();
    let id = open(player, OpenKind::Form(works));
    order(Order::Menu(
        player.0,
        MenuData {
            menu: id,
            title: menu.title,
            text: menu.text,
            buttons,
        },
    ));
}

enum Taken {
    Once(Work),
    Slot(u8, ChestWork),
}

pub(crate) fn answer(menu: u32, player: PlayerNumber, button: Option<u32>) {
    let taken = MENUS.with_borrow_mut(|menus| {
        let open = menus.open.get_mut(&player).filter(|open| open.id == menu)?;
        match &mut open.kind {
            OpenKind::Form(_) => {
                let OpenKind::Form(buttons) = menus.open.remove(&player)?.kind else {
                    return None;
                };
                let index = usize::try_from(button?).ok()?;
                buttons.into_iter().nth(index).map(Taken::Once)
            }
            OpenKind::Chest(slots) => match button {
                Some(slot) => {
                    let slot = u8::try_from(slot).ok()?;
                    slots.remove(&slot).map(|work| Taken::Slot(slot, work))
                }
                None => {
                    menus.open.remove(&player);
                    None
                }
            },
        }
    });
    match taken {
        Some(Taken::Once(work)) => work(Player(player)),
        Some(Taken::Slot(slot, mut work)) => {
            work(Player(player));
            MENUS.with_borrow_mut(|menus| {
                if let Some(open) = menus.open.get_mut(&player)
                    && open.id == menu
                    && let OpenKind::Chest(slots) = &mut open.kind
                {
                    slots.entry(slot).or_insert(work);
                }
            });
        }
        None => {}
    }
}

pub(crate) fn forget(player: PlayerNumber) {
    MENUS.with_borrow_mut(|menus| {
        menus.open.remove(&player);
    });
}
