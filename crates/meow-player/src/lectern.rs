use meow_nbt::NbtTag;
use meow_protocol::{ItemStack, SpawnCatalog};

use crate::book::{is_book, page_count};
use crate::record::RecordError;
use crate::stored_item::{StoredStack, read_stored, write_item};

pub(crate) const LECTERN: &str = "minecraft:lectern";
pub(crate) const TICKS_BETWEEN_PAGES: u8 = 5;
const BOOK: &str = "book";
const HAS_BOOK: &str = "hasBook";
const PAGE: &str = "page";
const TOTAL_PAGES: &str = "totalPages";

pub(crate) fn book_in(data: &NbtTag, catalog: &SpawnCatalog) -> Option<Option<ItemStack>> {
    let Some(book) = data.get(BOOK) else {
        return Some(None);
    };
    match read_stored(book, catalog) {
        StoredStack::Empty => Some(None),
        StoredStack::Known(stack) if stack.count == 1 && is_book(&stack, catalog) => {
            Some(Some(stack))
        }
        _ => None,
    }
}

pub(crate) fn with_book(
    data: NbtTag,
    book: Option<&ItemStack>,
    catalog: &SpawnCatalog,
) -> Result<Option<NbtTag>, RecordError> {
    let NbtTag::Compound(mut fields) = data else {
        return Ok(None);
    };
    for name in [BOOK, TOTAL_PAGES] {
        fields.remove(name);
    }
    fields.insert(HAS_BOOK.to_owned(), NbtTag::Byte(book.is_some().into()));
    fields.insert(PAGE.to_owned(), NbtTag::Int(0));
    if let Some(book) = book {
        fields.insert(BOOK.to_owned(), write_item(book, catalog)?);
        fields.insert(TOTAL_PAGES.to_owned(), NbtTag::Int(page_count(book)));
    }
    Ok(Some(NbtTag::Compound(fields)))
}

pub(crate) fn at_page(data: &NbtTag, page: u8, catalog: &SpawnCatalog) -> Option<NbtTag> {
    let page = i32::from(page);
    let book = book_in(data, catalog)??;
    if page >= page_count(&book) || data.get(PAGE).and_then(NbtTag::as_i32) == Some(page) {
        return None;
    }
    let mut fields = data.as_compound()?.clone();
    fields.insert(PAGE.to_owned(), NbtTag::Int(page));
    Some(NbtTag::Compound(fields))
}
