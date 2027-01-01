//! What who draws says of the character: `character.json`.

use serde::Deserialize;

use crate::characters::cells::{Piece, Point};
use crate::drawings::data::{LICENSE, known, parse, text};
use crate::events::{Fault, Kind, Told};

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

pub fn read(file: &[u8]) -> Result<Data, Told> {
    let kind = Kind::Character;
    let written: Written = parse(kind, file)?;
    known(kind, written.version, &written.license)?;
    let [wide, high] = written.face.eye;
    if !EYE_WIDE.contains(&wide) || !EYE_HIGH.contains(&high) {
        let why = "the size of the eyes is out of range";
        return Err(Told::character(Fault::Data, None, why));
    }
    Ok(Data {
        name: text(kind, written.name.as_deref(), "the name")?,
        author: text(kind, written.author.as_deref(), "the author")?,
        license: LICENSE,
        face: written.face,
        joints: written.points.checked()?,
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
    use crate::drawings::data::LETTERS;
    use crate::events::Part;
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

    fn fault(result: Result<Data, Told>) -> (Fault, Option<Part>) {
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
            assert_eq!(
                fault(result),
                (Fault::Point, Some(Part::Character(piece))),
                "{name}"
            );
        }
    }
}
