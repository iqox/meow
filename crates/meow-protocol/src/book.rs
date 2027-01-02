use meow_binary::{Reader, Writer};

use crate::error::ProtocolError;
use crate::interaction::read_block_pos;

pub const MAX_BOOK_PAGES: u8 = 50;
pub const MAX_PAGE_CHARACTERS: usize = 512;
pub const MAX_TITLE_CHARACTERS: usize = 16;
pub const MAX_AUTHOR_BYTES: usize = 256;
const MAX_CHARACTER_BYTES: usize = 4;
const MAX_PHOTO_BYTES: usize = 256;

const REPLACE: u32 = 0;
const ADD: u32 = 1;
const DELETE: u32 = 2;
const SWAP: u32 = 3;
const SIGN: u32 = 4;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BookChange {
    Replace { page: i32, text: String },
    Add { page: i32, text: String },
    Delete { page: i32 },
    Swap { pages: [i32; 2] },
    Sign { title: String, author: String },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BookEdit {
    pub slot: i32,
    pub change: BookChange,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PageTurn {
    pub page: u8,
    pub pages: u8,
    pub position: [i32; 3],
}

pub(crate) fn read_page_turn(reader: &mut Reader<'_>) -> Result<PageTurn, ProtocolError> {
    Ok(PageTurn {
        page: reader.read_u8()?,
        pages: reader.read_u8()?,
        position: read_block_pos(reader)?,
    })
}

pub(crate) fn write_page_turn(writer: &mut Writer<'_>, turn: &PageTurn) {
    writer.write_u8(turn.page);
    writer.write_u8(turn.pages);
    for axis in turn.position {
        writer.write_var_i32(axis);
    }
}

pub(crate) fn read_book_edit(reader: &mut Reader<'_>) -> Result<BookEdit, ProtocolError> {
    let slot = reader.read_var_i32()?;
    let written = |reader: &mut Reader<'_>| -> Result<(i32, String), ProtocolError> {
        let page = reader.read_var_i32()?;
        let text = reader.read_str(MAX_PAGE_CHARACTERS * MAX_CHARACTER_BYTES)?;
        reader.read_str(MAX_PHOTO_BYTES)?;
        Ok((page, text.to_owned()))
    };
    let change = match reader.read_var_u32()? {
        REPLACE => {
            let (page, text) = written(reader)?;
            BookChange::Replace { page, text }
        }
        ADD => {
            let (page, text) = written(reader)?;
            BookChange::Add { page, text }
        }
        DELETE => BookChange::Delete {
            page: reader.read_var_i32()?,
        },
        SWAP => BookChange::Swap {
            pages: [reader.read_var_i32()?, reader.read_var_i32()?],
        },
        SIGN => {
            let title = reader.read_str(MAX_TITLE_CHARACTERS * MAX_CHARACTER_BYTES)?;
            let author = reader.read_str(MAX_AUTHOR_BYTES)?;
            reader.read_str(MAX_AUTHOR_BYTES)?;
            BookChange::Sign {
                title: title.to_owned(),
                author: author.to_owned(),
            }
        }
        unknown => return Err(ProtocolError::InvalidBookEdit(unknown)),
    };
    Ok(BookEdit { slot, change })
}

pub(crate) fn write_book_edit(
    writer: &mut Writer<'_>,
    edit: &BookEdit,
) -> Result<(), ProtocolError> {
    writer.write_var_i32(edit.slot);
    let mut written = |kind: u32, page: i32, text: &str| -> Result<(), ProtocolError> {
        writer.write_var_u32(kind);
        writer.write_var_i32(page);
        writer.write_str(text)?;
        writer.write_str("")?;
        Ok(())
    };
    match &edit.change {
        BookChange::Replace { page, text } => written(REPLACE, *page, text)?,
        BookChange::Add { page, text } => written(ADD, *page, text)?,
        BookChange::Delete { page } => {
            writer.write_var_u32(DELETE);
            writer.write_var_i32(*page);
        }
        BookChange::Swap { pages } => {
            writer.write_var_u32(SWAP);
            for page in pages {
                writer.write_var_i32(*page);
            }
        }
        BookChange::Sign { title, author } => {
            writer.write_var_u32(SIGN);
            writer.write_str(title)?;
            writer.write_str(author)?;
            writer.write_str("")?;
        }
    }
    Ok(())
}
