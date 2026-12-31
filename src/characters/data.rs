//! What who draws says of the character: `character.json`. Whatever is not known is refused, and
//! nothing that it says is repeated in an error.

use serde::Deserialize;

use crate::characters::cells::{Piece, Point};
use crate::events::{Fault, Told};

/// Bytes of the largest file that is read.
pub const HEAVIEST: u64 = 8 * 1024;

const VERSION: u32 = 1;
/// The only one with which a character can be drawn.
const LICENSE: &str = "CC-BY-4.0";
/// The longest name.
const LETTERS: usize = 40;

/// Half of an eye, as wide and as high: around those of the included characters, that are 19×27.
const EYE_WIDE: std::ops::RangeInclusive<f64> = 8.0..=40.0;
const EYE_HIGH: std::ops::RangeInclusive<f64> = 8.0..=50.0;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    version: u32,
    name: Option<String>,
    author: Option<String>,
    license: String,
    face: Face,
    #[serde(default)]
    points: Points,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Face {
    pub ink: Color,
    pub white: Color,
    pub iris: Color,
    pub brow: Color,
    pub lips: Color,
    pub tongue: Color,
    pub eye: [f64; 2],
}

/// `#rrggbb`, and nothing else that the window could take for a color.
#[derive(Debug, Clone, PartialEq, Deserialize, serde::Serialize)]
#[serde(try_from = "String")]
pub struct Color(String);

impl TryFrom<String> for Color {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let digits = text.strip_prefix('#').filter(|digits| digits.len() == 6);
        match digits {
            Some(digits) if digits.bytes().all(|digit| digit.is_ascii_hexdigit()) => {
                Ok(Self(text.to_ascii_lowercase()))
            }
            _ => Err("a color is not one"),
        }
    }
}

type Pair = [f64; 2];

/// Pixels of the whole sheet.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Points {
    eyes: Option<[Pair; 2]>,
    mouth: Option<Pair>,
    neck: Option<Pair>,
    shoulder_l: Option<Pair>,
    shoulder_r: Option<Pair>,
    hip_l: Option<Pair>,
    hip_r: Option<Pair>,
    elbow: Option<Pair>,
    floor: Option<Pair>,
    mic: Option<Pair>,
}

/// The points of a character: each one is in the cell of its piece.
#[derive(Debug, Clone, PartialEq)]
pub struct Joints {
    pub eyes: [Point; 2],
    pub mouth: Point,
    pub neck: Point,
    pub shoulder_l: Point,
    pub shoulder_r: Point,
    pub hip_l: Point,
    pub hip_r: Point,
    pub elbow: Point,
    pub floor: Point,
    pub mic: Point,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Data {
    pub name: String,
    pub author: String,
    pub license: &'static str,
    pub face: Face,
    pub joints: Joints,
}

fn wrong(detail: impl Into<String>) -> Told {
    Told::character(Fault::Data, None, detail)
}

pub fn read(file: &[u8]) -> Result<Data, Told> {
    // Some editors of Windows begin a file with this.
    let file = file.strip_prefix(b"\xef\xbb\xbf").unwrap_or(file);
    let written: Written = serde_json::from_slice(file).map_err(|error| {
        // Its message can have words of the file.
        let (line, column) = (error.line(), error.column());
        wrong(format!("wrong data at line {line}, column {column}"))
    })?;
    if written.version != VERSION {
        return Err(wrong("the data have another version"));
    }
    if written.license != LICENSE {
        return Err(wrong("the license is another one"));
    }
    let [wide, high] = written.face.eye;
    if !EYE_WIDE.contains(&wide) || !EYE_HIGH.contains(&high) {
        return Err(wrong("the size of the eyes is out of range"));
    }
    Ok(Data {
        name: text(written.name, "the name")?,
        author: text(written.author, "the author")?,
        license: LICENSE,
        face: written.face,
        joints: written.points.checked()?,
    })
}

/// A short line, as it can be shown.
fn text(given: Option<String>, what: &str) -> Result<String, Told> {
    let given = given.unwrap_or_default();
    let text = given.trim();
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
    Err(Told::character(Fault::Text, None, format!("{what} {why}")))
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

impl Points {
    /// Those that are not said are where the guide has them.
    fn checked(self) -> Result<Joints, Told> {
        use Piece::{ArmR, ForeR, Head, LegR, Torso};
        let [left, right] = self.eyes.map_or([None; 2], |eyes| eyes.map(Some));
        Ok(Joints {
            eyes: [
                point(left, [302.0, 390.0], Head)?,
                point(right, [374.0, 390.0], Head)?,
            ],
            mouth: point(self.mouth, [338.0, 452.0], Head)?,
            neck: point(self.neck, [900.0, 169.0], Torso)?,
            shoulder_l: point(self.shoulder_l, [797.0, 193.0], Torso)?,
            shoulder_r: point(self.shoulder_r, [999.0, 193.0], Torso)?,
            hip_l: point(self.hip_l, [836.0, 517.0], Torso)?,
            hip_r: point(self.hip_r, [954.0, 517.0], Torso)?,
            elbow: point(self.elbow, [200.0, 905.0], ArmR)?,
            floor: point(self.floor, [1352.0, 455.0], LegR)?,
            mic: point(self.mic, [1042.0, 915.0], ForeR)?,
        })
    }
}

fn point(given: Option<Pair>, or: Pair, piece: Piece) -> Result<Point, Told> {
    let [x, y] = given.unwrap_or(or);
    let point = Point { x, y };
    if !piece.cell().area.has(point) {
        let why = "a point is out of its cell";
        return Err(Told::character(Fault::Point, Some(piece), why));
    }
    Ok(point)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn data() -> Value {
        json!({
            "version": 1, "name": "Luna", "author": "Ana", "license": "CC-BY-4.0",
            "face": {
                "ink": "#2a1840", "white": "#FFFAF0", "iris": "#6b3fb0", "brow": "#3b2358",
                "lips": "#5a1f3f", "tongue": "#ee7f7a", "eye": [19, 27]
            }
        })
    }

    fn with(place: &str, value: Value) -> Result<Data, Told> {
        let mut data = data();
        let (parent, name) = place.rsplit_once('/').unwrap();
        data.pointer_mut(parent).unwrap()[name] = value;
        read(data.to_string().as_bytes())
    }

    fn fault(result: Result<Data, Told>) -> (Fault, Option<Piece>) {
        let flaw = result.unwrap_err().flaw.unwrap();
        (flaw.why, flaw.piece)
    }

    #[test]
    fn reads_what_somebody_says() {
        let plain = read(data().to_string().as_bytes()).unwrap();
        assert_eq!(
            (plain.name.as_str(), plain.author.as_str()),
            ("Luna", "Ana")
        );
        assert_eq!(plain.face.white, Color("#fffaf0".into()));
        assert_eq!(plain.joints.elbow, Point { x: 200.0, y: 905.0 });
        // The points of the specification are those that nobody has to say.
        let points = json!({
            "eyes": [[302, 390], [374, 390]], "mouth": [338, 452], "neck": [900, 169],
            "shoulderL": [797, 193], "shoulderR": [999, 193], "hipL": [836, 517],
            "hipR": [954, 517], "elbow": [200, 905], "floor": [1352, 455], "mic": [1042, 915]
        });
        assert_eq!(with("/points", points).unwrap(), plain);
        assert_eq!(with("/points", json!({})).unwrap(), plain);
        let moved = with("/points", json!({ "mouth": [330.5, 460] })).unwrap();
        assert_eq!(moved.joints.mouth, Point { x: 330.5, y: 460.0 });
        let marked = [b"\xef\xbb\xbf", data().to_string().as_bytes()].concat();
        assert_eq!(read(&marked).unwrap(), plain);
    }

    #[test]
    fn refuses_what_it_does_not_know() {
        for (place, value) in [
            ("/version", json!(2)),
            ("/version", json!("1")),
            ("/name", json!(5)),
            ("/license", json!("CC-BY-SA-4.0")),
            ("/license", Value::Null),
            ("/script", json!("alert(1)")),
            ("/face", json!({})),
            ("/face/hair", json!("#000000")),
            ("/face/ink", json!("red")),
            ("/face/ink", json!("#fff")),
            ("/face/ink", json!("#ffffff00")),
            ("/face/ink", json!("#ñfff")),
            ("/face/ink", json!("url(https://example.com)")),
            ("/face/eye", json!([19])),
            ("/face/eye", json!([0, 27])),
            ("/face/eye", json!([19, 5000])),
            ("/points", json!({ "knee": [1, 2] })),
            ("/points", json!({ "eyes": [[302, 390]] })),
            ("/points", json!({ "mouth": [1, 2, 3] })),
            ("/points", json!({ "mouth": "338,452" })),
        ] {
            let result = with(place, value.clone());
            assert_eq!(fault(result), (Fault::Data, None), "{place} {value}");
        }
        for text in ["", "{", "[]", "null", "{}", "\0", "[[[[[[[["] {
            assert_eq!(fault(read(text.as_bytes())), (Fault::Data, None), "{text}");
        }
        let twice = data().to_string().replacen('{', r#"{"name":"Sol","#, 1);
        assert_eq!(fault(read(twice.as_bytes())), (Fault::Data, None));
        let after = data().to_string() + "{}";
        assert_eq!(fault(read(after.as_bytes())), (Fault::Data, None));
        // A word of the file could be anything.
        let told = with("/private", json!(1)).unwrap_err();
        assert!(!told.detail.contains("private"), "{}", told.detail);
    }

    #[test]
    fn a_name_is_a_short_line() {
        let long = "ñ".repeat(LETTERS);
        for (name, shown) in [
            ("  Ana López ", "Ana López"),
            ("歌", "歌"),
            ("👩‍🎤", "👩‍🎤"),
            ("<b>&\"", "<b>&\""),
            (long.as_str(), long.as_str()),
        ] {
            assert_eq!(with("/name", json!(name)).unwrap().name, shown);
            assert_eq!(with("/author", json!(name)).unwrap().author, shown);
        }
        let longer = format!("{long}a");
        for name in [
            "",
            "   ",
            "a\nb",
            "a\u{0}",
            "a\u{7f}b",
            "a\u{85}b",
            "\u{202e}anA",
            "a\u{2066}b",
            "a\u{200f}b",
            "a\u{2028}b",
            "\u{200b}",
            "\u{200d}",
            "\u{200c} \u{fe0f}",
            "\u{feff}a\u{feff}",
            &longer,
        ] {
            for place in ["/name", "/author"] {
                let result = with(place, json!(name));
                assert_eq!(fault(result), (Fault::Text, None), "{place} {name:?}");
            }
        }
        assert_eq!(fault(with("/name", Value::Null)), (Fault::Text, None));
    }

    #[test]
    fn a_name_can_be_of_any_script() {
        for name in [
            "José Ñáñez",
            "Nguyễn Thị Ánh",
            // The same accents apart from their letters.
            "Nguye\u{302}\u{303}n",
            "Σοφία",
            "Дмитрий",
            "שָׁלוֹם",
            "محمّد",
            "می\u{200c}خواهم",
            "क्\u{200d}ष",
            "শ্রী",
            // The last letter of some names in Malayalam.
            "രാജന്\u{200d}",
            "ශ්\u{200d}රී",
            "ณัฐพงษ์",
            "བསྟན་འཛིན",
            "မောင်",
            "မ\u{fe00}",
            "សុខា",
            "ᠬᠠᠷ\u{180e}ᠠ",
            "ᠠ\u{180b}ᠨ",
            "김민준",
            "\u{1100}\u{1161}\u{11a8}",
            "歌",
            // Two shapes of an ideograph that are in names of Japan.
            "葛\u{e0100}城",
            "神\u{fe00}谷",
            "ア゛",
            "⠁⠝⠁",
            "𞤀𞤣𞤤𞤢𞤥",
        ] {
            assert_eq!(with("/name", json!(name)).unwrap().name, name, "{name:?}");
        }
        for name in [
            "Ana 🎤",
            "👩🏽\u{200d}🎤",
            "❤\u{fe0f}",
            "👩\u{200d}❤\u{fe0f}\u{200d}👨",
            "🏳\u{fe0f}\u{200d}🌈",
            "1\u{fe0f}\u{20e3}",
            "🇭🇳",
            "©\u{fe0f}",
        ] {
            assert_eq!(
                with("/author", json!(name)).unwrap().author,
                name,
                "{name:?}"
            );
        }
    }

    #[test]
    fn what_nobody_sees_is_not_in_a_name() {
        let never = [
            0xad, 0x34f, 0x61c, 0x70f, 0x115f, 0x1160, 0x17b4, 0x17b5, 0x180b, 0x180e, 0x180f,
            0x200b, 0x200c, 0x200d, 0x200e, 0x202a, 0x2060, 0x2065, 0x206f, 0x2800, 0x3164, 0xe000,
            0xfdd0, 0xfe00, 0xfe0d, 0xfe0e, 0xfe0f, 0xfeff, 0xffa0, 0xfff0, 0xfff9, 0xfffb, 0xfffe,
            0x13430, 0x1bca0, 0x1d173, 0x1d17a, 0x1ffff, 0xe0000, 0xe0001, 0xe0041, 0xe007f,
            0xe0100, 0xe0101, 0xe01ef, 0xe0fff, 0xf0000, 0x10ffff,
        ];
        for code in never {
            let one = char::from_u32(code).unwrap();
            for name in [
                one.to_string(),
                format!("{one} {one}"),
                format!("Ana{one}"),
                format!("Ana{one}{one}{one}"),
                format!("A{one}na"),
                format!("Ana {one}Luz"),
                format!("歌\u{3000}{one}花"),
            ] {
                let result = with("/name", json!(name));
                assert_eq!(fault(result), (Fault::Text, None), "{code:x} {name:?}");
            }
        }
        // Not even after a letter that can have one.
        for name in [
            "می\u{200c}\u{200c}خ",
            "می\u{200c}\u{200d}خ",
            "葛\u{e0100}\u{e0101}",
            "葛\u{e0041}",
            "❤\u{fe0f}\u{fe0f}",
            "❤\u{200d}\u{fe0f}",
            "歌\u{180b}",
            "🏴\u{e0067}\u{e0062}\u{e007f}",
        ] {
            let result = with("/name", json!(name));
            assert_eq!(fault(result), (Fault::Text, None), "{name:?}");
        }
    }

    #[test]
    fn a_point_is_in_the_cell_of_its_piece() {
        for (name, point, piece) in [
            ("mouth", json!([640, 452]), Piece::Head),
            ("mouth", json!([338, -1]), Piece::Head),
            ("eyes", json!([[302, 390], [374, 1390]]), Piece::Head),
            ("neck", json!([639.9, 169]), Piece::Torso),
            ("shoulderL", json!([1152, 193]), Piece::Torso),
            ("shoulderR", json!([99, 193]), Piece::Torso),
            ("hipL", json!([836, 640]), Piece::Torso),
            ("hipR", json!([1e300, 517]), Piece::Torso),
            ("elbow", json!([200, 265]), Piece::ArmR),
            ("floor", json!([200, 455]), Piece::LegR),
            ("mic", json!([242, 275]), Piece::ForeR),
        ] {
            let result = with("/points", json!({ name: point }));
            assert_eq!(fault(result), (Fault::Point, Some(piece)), "{name}");
        }
    }
}
