use std::collections::BTreeMap;
use std::sync::Arc;

use meow_nbt::NbtTag;
use meow_protocol::{
    BookChange, ItemStack, MAX_BOOK_PAGES, MAX_PAGE_CHARACTERS, MAX_TITLE_CHARACTERS, SpawnCatalog,
};

use crate::record::current_item;

pub(crate) const WRITABLE: &str = "minecraft:writable_book";
const WRITTEN: &str = "minecraft:written_book";
const PAGES: &str = "pages";
const CONTENTS: [&str; 2] = [PAGES, "Items"];
const TEXT: &str = "text";
const PHOTO: &str = "photoname";
const MAX_BOOK_BYTES: usize = 16 * 1024;

pub(crate) fn edited(
    book: &ItemStack,
    change: &BookChange,
    writer: Option<&str>,
    catalog: &SpawnCatalog,
) -> Option<ItemStack> {
    let mut fields = book
        .nbt
        .as_deref()
        .and_then(NbtTag::as_compound)
        .cloned()
        .unwrap_or_default();
    let mut pages = pages_of(&fields);
    let number = |page: i32| {
        u8::try_from(page)
            .ok()
            .filter(|page| *page < MAX_BOOK_PAGES)
            .map(usize::from)
    };
    let mut next = book.clone();
    match change {
        BookChange::Replace { page, text } => {
            let page = number(*page)?;
            pad(&mut pages, page + 1);
            *pages.get_mut(page)? = clean(text, MAX_PAGE_CHARACTERS)?;
        }
        BookChange::Add { page, text } => {
            let page = number(*page)?;
            pad(&mut pages, page);
            pages.insert(page, clean(text, MAX_PAGE_CHARACTERS)?);
        }
        BookChange::Delete { page } => {
            let page = number(*page).filter(|page| *page < pages.len())?;
            pages.remove(page);
        }
        BookChange::Swap {
            pages: [one, other],
        } => {
            let (one, other) = (number(*one)?, number(*other)?);
            pad(&mut pages, one.max(other) + 1);
            pages.swap(one, other);
        }
        BookChange::Sign { title, author } => {
            let text = |text: &str| NbtTag::String(text.to_owned());
            let title = clean(title, MAX_TITLE_CHARACTERS)?;
            let author = clean(author, MAX_PAGE_CHARACTERS)?;
            fields.insert("title".to_owned(), text(title.trim()));
            fields.insert("author".to_owned(), text(writer.unwrap_or(&author)));
            fields.insert("generation".to_owned(), NbtTag::Int(0));
            next.network_id = current_item(WRITTEN, 0, catalog)?.0;
        }
    }
    let size: usize = pages.iter().map(|page| page.len() + PAGES.len()).sum();
    if pages.len() > usize::from(MAX_BOOK_PAGES) || size > MAX_BOOK_BYTES {
        return None;
    }
    let pages = pages.into_iter().map(|text| {
        let page = [(TEXT, text), (PHOTO, String::new())];
        NbtTag::Compound(
            page.map(|(name, text)| (name.to_owned(), NbtTag::String(text)))
                .into(),
        )
    });
    fields.insert(PAGES.to_owned(), NbtTag::List(pages.collect()));
    next.count = 1;
    next.nbt = Some(Arc::new(NbtTag::Compound(fields)));
    Some(next)
}

pub(crate) fn is_book(item: &ItemStack, catalog: &SpawnCatalog) -> bool {
    [WRITABLE, WRITTEN].iter().any(|name| {
        current_item(name, 0, catalog).is_some_and(|(network_id, _)| network_id == item.network_id)
    })
}

pub(crate) fn page_count(book: &ItemStack) -> i32 {
    let pages = book.nbt.as_deref().and_then(|nbt| nbt.get(PAGES));
    let count = pages.and_then(NbtTag::as_list).map_or(0, <[NbtTag]>::len);
    i32::try_from(count).unwrap_or(i32::MAX)
}

pub(crate) fn without_contents(item: &mut ItemStack) {
    let fields = item.nbt.as_deref().and_then(NbtTag::as_compound);
    if let Some(fields) =
        fields.filter(|fields| CONTENTS.iter().any(|name| fields.contains_key(*name)))
    {
        let mut fields = fields.clone();
        for name in CONTENTS {
            fields.remove(name);
        }
        item.nbt = (!fields.is_empty()).then(|| Arc::new(NbtTag::Compound(fields)));
    }
}

fn pages_of(fields: &BTreeMap<String, NbtTag>) -> Vec<String> {
    let pages = fields.get(PAGES).and_then(NbtTag::as_list);
    let text = |page: &NbtTag| page.get(TEXT).and_then(NbtTag::as_str).map(str::to_owned);
    pages
        .into_iter()
        .flatten()
        .map(|page| text(page).unwrap_or_default())
        .collect()
}

fn pad(pages: &mut Vec<String>, count: usize) {
    if pages.len() < count {
        pages.resize(count, String::new());
    }
}

fn clean(text: &str, most: usize) -> Option<String> {
    let text: String = text
        .chars()
        .filter(|letter| *letter == '\n' || !letter.is_control())
        .collect();
    (text.chars().count() <= most).then_some(text)
}
