pub const MAX_CHAT_CHARACTERS: usize = 512;
pub const CHAT_BURST: u32 = 5;
pub const CHAT_PER_SECOND: u32 = 1;
pub const COMMAND_BURST: u32 = 10;
pub const COMMANDS_PER_SECOND: u32 = 2;

const FORMATTING_MARK: char = '§';

#[must_use]
pub fn clean_message(message: &str) -> String {
    clean(message, false)
}

pub(crate) fn clean_format(message: &str) -> String {
    clean(message, true)
}

fn clean(message: &str, keeps_formatting: bool) -> String {
    let mut cleaned = String::with_capacity(message.len());
    let mut letters = message.chars().peekable();
    while let Some(letter) = letters.next() {
        match letter {
            FORMATTING_MARK if keeps_formatting => {
                if let Some(code) = letters.next_if(char::is_ascii_alphanumeric) {
                    cleaned.push(letter);
                    cleaned.push(code);
                }
            }
            FORMATTING_MARK => {
                letters.next();
            }
            '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => {}
            _ if letter.is_control() || letter.is_whitespace() => cleaned.push(' '),
            _ => cleaned.push(letter),
        }
    }
    let mut line = cleaned.trim();
    if keeps_formatting && let Some((end, _)) = line.char_indices().nth(MAX_CHAT_CHARACTERS) {
        line = line[..end].trim_end_matches(FORMATTING_MARK).trim_end();
    }
    line.to_owned()
}
