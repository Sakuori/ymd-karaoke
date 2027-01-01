//! What who draws says of the stage, and what ymd needs to show it: both are a `stage.json`.

use serde::{Deserialize, Serialize};

use crate::drawings::data::{LICENSE, by_name, known, parse, text};
use crate::drawings::pixels::Area;
use crate::events::{Kind, Told};
use crate::stages::cells::Piece;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    version: u32,
    name: Option<String>,
    author: Option<String>,
    license: String,
}

#[derive(Debug, PartialEq)]
pub struct Data {
    pub name: String,
    pub author: String,
}

pub fn read(file: &[u8]) -> Result<Data, Told> {
    let kind = Kind::Stage;
    let written: Written = parse(kind, file)?;
    known(kind, written.version, &written.license)?;
    Ok(Data {
        name: text(kind, written.name.as_deref(), "the name")?,
        author: text(kind, written.author.as_deref(), "the author")?,
    })
}

#[derive(Debug, Serialize)]
struct Shown<'a> {
    name: &'a str,
    author: &'a str,
    license: &'static str,
    /// Where each one is in the new sheet.
    #[serde(serialize_with = "by_name")]
    pieces: &'a [(Piece, Area)],
}

pub fn write(data: &Data, pieces: &[(Piece, Area)]) -> Result<Vec<u8>, Told> {
    let shown = Shown {
        name: &data.name,
        author: &data.author,
        license: LICENSE,
        pieces,
    };
    // It has nothing that is not a number or a text.
    serde_json::to_vec(&shown).map_err(|error| Told::new(Kind::Internal, error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::{Fault, Flaw};
    use serde_json::{Value, json};

    fn with(name: &str, value: Value) -> Result<Data, Told> {
        let mut data = json!({
            "version": 1, "name": "Arrecife", "author": "Ana", "license": "CC-BY-4.0"
        });
        data[name] = value;
        read(data.to_string().as_bytes())
    }

    #[test]
    fn only_the_name_and_the_author_are_of_who_draws() {
        let data = with("name", json!("  Arrecife 歌 ")).unwrap();
        let expected = Data {
            name: "Arrecife 歌".into(),
            author: "Ana".into(),
        };
        assert_eq!(data, expected);
        for (name, value, why) in [
            ("version", json!(2), Fault::Data),
            ("license", json!("MIT"), Fault::Data),
            ("license", Value::Null, Fault::Data),
            ("name", json!(5), Fault::Data),
            ("lights", json!("#ffffff"), Fault::Data),
            ("name", Value::Null, Fault::Text),
            ("name", json!("  "), Fault::Text),
            ("author", json!("a".repeat(41)), Fault::Text),
            ("author", json!("Ana\u{202e}gnp"), Fault::Text),
        ] {
            let told = with(name, value).unwrap_err();
            assert_eq!(told.kind, Kind::Stage, "{name}");
            assert_eq!(told.flaw, Some(Flaw { why, piece: None }), "{name}");
        }
        for file in ["", "{}", "[]", "null"] {
            let told = read(file.as_bytes()).unwrap_err();
            assert_eq!(told.flaw.map(|flaw| flaw.why), Some(Fault::Data), "{file}");
        }
    }

    #[test]
    fn says_where_each_piece_is() {
        let data = with("author", json!("Ana")).unwrap();
        let pieces = [
            (Piece::Sky, Area::new(0, 0, 1060, 596)),
            (Piece::LampA, Area::new(1062, 2, 90, 200)),
        ];
        let file = String::from_utf8(write(&data, &pieces).unwrap()).unwrap();
        assert_eq!(
            file,
            concat!(
                r#"{"name":"Arrecife","author":"Ana","license":"CC-BY-4.0","pieces":"#,
                r#"{"sky":{"x":0,"y":0,"w":1060,"h":596},"lampA":{"x":1062,"y":2,"w":90,"h":200}}}"#
            )
        );
    }
}
