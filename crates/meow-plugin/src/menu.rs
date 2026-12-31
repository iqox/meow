use std::cell::RefCell;
use std::collections::BTreeMap;

use meow_contract::{FormField, MenuButton, MenuData, Order, PlayerNumber};

pub use meow_contract::FormValue;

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
    Questions(Submit),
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
            OpenKind::Questions(_) => {
                menus.open.remove(&player);
                None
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

type Submit = Box<dyn FnOnce(Player, Vec<FormValue>)>;

pub struct Form {
    title: String,
    fields: Vec<FormField>,
}

impl Form {
    #[must_use]
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            fields: Vec::new(),
        }
    }

    #[must_use]
    pub fn text(mut self, label: &str, hint: &str, default: &str) -> Self {
        self.fields
            .push(FormField::Text(label.into(), hint.into(), default.into()));
        self
    }

    #[must_use]
    pub fn slider(mut self, label: &str, min: i32, max: i32, step: u16, default: i32) -> Self {
        self.fields
            .push(FormField::Slider(label.into(), min, max, step, default));
        self
    }

    #[must_use]
    pub fn toggle(mut self, label: &str, default: bool) -> Self {
        self.fields.push(FormField::Toggle(label.into(), default));
        self
    }

    #[must_use]
    pub fn dropdown(mut self, label: &str, choices: &[&str]) -> Self {
        self.fields.push(FormField::Dropdown(
            label.into(),
            choices.iter().map(|choice| (*choice).into()).collect(),
        ));
        self
    }
}

pub(crate) fn show_form(player: Player, form: Form, submit: Submit) {
    let id = open(player, OpenKind::Questions(submit));
    order(Order::ShowForm(player.0, id, form.title, form.fields));
}

pub(crate) fn submit(menu: u32, player: PlayerNumber, values: Vec<FormValue>) {
    let work = MENUS.with_borrow_mut(|menus| {
        let open = menus.open.get(&player)?;
        if open.id != menu || !matches!(open.kind, OpenKind::Questions(_)) {
            return None;
        }
        match menus.open.remove(&player)?.kind {
            OpenKind::Questions(work) => Some(work),
            _ => None,
        }
    });
    if let Some(work) = work {
        work(Player(player), values);
    }
}
