//! What who draws says of a drawing: a file with the version, the name, the author and the license.
//! Whatever is not known is refused, and nothing that it says is repeated in an error.

use serde::de::DeserializeOwned;
use serde::{Serialize, Serializer};

use crate::events::{Fault, Kind, Told};

/// Bytes of the largest file that is read.
pub const HEAVIEST: u64 = 8 * 1024;

const VERSION: u32 = 1;
/// The only one with which something can be drawn.
pub const LICENSE: &str = "CC-BY-4.0";
/// The longest name.
pub const LETTERS: usize = 40;

fn wrong(kind: Kind, detail: impl Into<String>) -> Told {
    Told::drawing(kind, Fault::Data, None, detail)
}

pub fn parse<T: DeserializeOwned>(kind: Kind, file: &[u8]) -> Result<T, Told> {
    // Some editors of Windows begin a file with this.
    let file = file.strip_prefix(b"\xef\xbb\xbf").unwrap_or(file);
    serde_json::from_slice(file).map_err(|error| {
        // Its message can have words of the file.
        let (line, column) = (error.line(), error.column());
        wrong(kind, format!("wrong data at line {line}, column {column}"))
    })
}

/// Whether it is of this version, and with the license that is asked for.
pub fn known(kind: Kind, version: u32, license: &str) -> Result<(), Told> {
    if version != VERSION {
        return Err(wrong(kind, "the data have another version"));
    }
    if license != LICENSE {
        return Err(wrong(kind, "the license is another one"));
    }
    Ok(())
}

/// What is said of each piece, in their order.
pub fn by_name<P: Serialize, T: Serialize, S: Serializer>(
    pieces: &[(P, T)],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_map(pieces.iter().map(|(piece, said)| (piece, said)))
}

/// A short line, as it can be shown.
pub fn text(kind: Kind, given: Option<&str>, what: &str) -> Result<String, Told> {
    let text = given.unwrap_or_default().trim();
    let seen = |letter: char| !letter.is_whitespace() && unseen(letter).is_none();
    let why = if !text.chars().any(seen) {
        "is missing"
    } else if text.chars().count() > LETTERS {
        "is too long"
    } else if has_hidden(text) {
        "has something that is not a letter"
    } else {
        return Ok(text.to_owned());
    };
    Err(Told::drawing(
        kind,
        Fault::Text,
        None,
        format!("{what} {why}"),
    ))
}

/// What is in a text and nobody sees.
#[derive(Clone, Copy, PartialEq)]
enum Unseen {
    /// It has no place in a name.
    Never,
    /// Chooses another shape of the letter before it.
    Shape,
    /// Joins the letters around it, or keeps them apart.
    Joiner,
}

/// What Unicode says that is not shown, what changes the direction or breaks the line, the blanks
/// that are not spaces, and what has no shape of its own.
#[rustfmt::skip]
const NEVER: [(char, char); 20] = [
    ('\u{ad}', '\u{ad}'), ('\u{34f}', '\u{34f}'), ('\u{61c}', '\u{61c}'), ('\u{70f}', '\u{70f}'),
    ('\u{115f}', '\u{1160}'), ('\u{17b4}', '\u{17b5}'), ('\u{200b}', '\u{200f}'),
    ('\u{2028}', '\u{202e}'), ('\u{2060}', '\u{206f}'), ('\u{2800}', '\u{2800}'),
    ('\u{3164}', '\u{3164}'), ('\u{e000}', '\u{f8ff}'), ('\u{fdd0}', '\u{fdef}'),
    ('\u{feff}', '\u{feff}'), ('\u{ffa0}', '\u{ffa0}'), ('\u{fff0}', '\u{fffb}'),
    ('\u{13430}', '\u{1343f}'), ('\u{1bca0}', '\u{1bca3}'), ('\u{1d173}', '\u{1d17a}'),
    // From here on there are only shapes, and letters that each one invents.
    ('\u{e0000}', char::MAX),
];

fn unseen(letter: char) -> Option<Unseen> {
    // The last two of each 65536 are none.
    let is_none = letter.is_control() || u32::from(letter) & 0xfffe == 0xfffe;
    match letter {
        '\u{180b}'..='\u{180d}' | '\u{180f}' | '\u{fe00}'..='\u{fe0f}' => Some(Unseen::Shape),
        '\u{e0100}'..='\u{e01ef}' => Some(Unseen::Shape),
        '\u{180e}' | '\u{200c}' | '\u{200d}' => Some(Unseen::Joiner),
        _ => {
            let is_never = |(from, to): &(char, char)| (*from..=*to).contains(&letter);
            (is_none || NEVER.iter().any(is_never)).then_some(Unseen::Never)
        }
    }
}

/// Whether what is not seen after a letter does something to it. After any other one it is only a
/// way to hide something.
fn fits(letter: char, after: char) -> bool {
    match after {
        '\u{180b}'..='\u{180f}' => matches!(letter, '\u{1800}'..='\u{18aa}'),
        // The emojis, some of which are a digit or a sign.
        '\u{fe0e}' | '\u{fe0f}' => matches!(
            letter,
            '#' | '*' | '0'..='9' | '©' | '®' | '\u{203c}'..='\u{3299}' | '\u{1f000}'..='\u{1faff}'
        ),
        // The ideographs, and those of Myanmar.
        '\u{fe00}'..='\u{fe0d}' | '\u{e0100}'.. => {
            matches!(
                letter,
                '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{3ffff}'
            ) || after < '\u{e0100}' && matches!(letter, '\u{1000}'..='\u{109f}')
        }
        // From the Arabic script on, and the emojis.
        _ => letter >= '\u{600}',
    }
}

/// After each letter that is seen there can be one that chooses its shape and one that joins it.
fn has_hidden(text: &str) -> bool {
    let (mut letter, mut last) = (None, None);
    text.chars().any(|next| {
        let kind = unseen(next);
        let before = std::mem::replace(&mut last, kind);
        let goes = match kind {
            None => {
                letter = Some(next).filter(|next| !next.is_whitespace());
                return false;
            }
            Some(Unseen::Never) => false,
            Some(Unseen::Shape) => before.is_none(),
            Some(Unseen::Joiner) => before != Some(Unseen::Joiner),
        };
        !goes || letter.is_none_or(|letter| !fits(letter, next))
    })
}
