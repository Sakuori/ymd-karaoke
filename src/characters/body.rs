//! The character as ymd moves it: `Character` in its `characters.ts`, with who drew it and the
//! license. Everything is measured in units of the character, and one is a pixel of the sheet that
//! is painted.

use std::ops::RangeInclusive;

use serde::{Serialize, Serializer};

use crate::characters::cells::{Piece, Point};
use crate::characters::data::{Color, Data, Face, Joints};
use crate::characters::pieces::Place;
use crate::events::{Fault, Told};

/// How tall one is, as those that come with ymd.
const TALL: u32 = 1130;
/// What a pixel of the new sheet measures.
const SCALE: u32 = 2;
/// ymd draws the face with lines that have a width of their own. With this, that of the included
/// characters, they are as thick as in them.
const FACE: f64 = 0.86;

/// From the shoulder to the elbow, from there to the microphone and from the hip to the floor. In
/// the included characters they are 175, 277 and 365: it can be from a 60 % to a 140 % of that.
const ARM: RangeInclusive<f64> = 105.0..=245.0;
const FOREARM: RangeInclusive<f64> = 166.0..=388.0;
const LEG: RangeInclusive<f64> = 219.0..=511.0;
/// The forearm hangs right under the shoulder, so the elbow can't be further to a side than this.
const ASIDE: f64 = 60.0;
/// With a forearm that is longer than the arm by more than this, the microphone would never get
/// near the mouth. In the included characters it is 102.
const LONGER: f64 = 160.0;

#[derive(Debug, Serialize)]
pub struct Character<'a> {
    name: &'a str,
    author: &'a str,
    license: &'static str,
    tall: u32,
    #[serde(serialize_with = "by_name")]
    pieces: Vec<(Piece, Shape)>,
    joints: Body,
    #[serde(serialize_with = "short")]
    arm: f64,
    #[serde(serialize_with = "short")]
    leg: f64,
    mic: Spot,
    face: Drawn<'a>,
}

/// A point from another one.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
struct Spot {
    #[serde(serialize_with = "short")]
    x: f64,
    #[serde(serialize_with = "short")]
    y: f64,
}

#[derive(Debug, Serialize)]
struct Shape {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    scale: u32,
    pivot: Spot,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    flip: bool,
}

/// From the hip.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Body {
    neck: Spot,
    shoulder_l: Spot,
    shoulder_r: Spot,
    hip_l: Spot,
    hip_r: Spot,
}

/// From the neck.
#[derive(Debug, Serialize)]
struct Drawn<'a> {
    scale: f64,
    eyes: [Spot; 2],
    mouth: Spot,
    eye: Eye,
    ink: &'a Color,
    white: &'a Color,
    iris: &'a Color,
    brow: &'a Color,
    lips: &'a Color,
    tongue: &'a Color,
}

#[derive(Debug, Serialize)]
struct Eye {
    #[serde(serialize_with = "short")]
    w: f64,
    #[serde(serialize_with = "short")]
    h: f64,
}

impl Spot {
    fn from(to: Point, from: Point, unit: f64) -> Self {
        Self {
            x: (to.x - from.x) / unit,
            y: (to.y - from.y) / unit,
        }
    }
}

/// Whether a body can move with these joints.
pub fn check(joints: &Joints) -> Result<(), Told> {
    let lengths = Lengths::new(joints);
    let forearm = lengths.mic.x.hypot(lengths.mic.y);
    let checks = [
        (
            joints.shoulder_l.x < joints.shoulder_r.x && joints.hip_l.x < joints.hip_r.x,
            Piece::Torso,
            "the left and the right are the other way round",
        ),
        (
            ARM.contains(&lengths.arm) && lengths.aside.abs() <= ASIDE,
            Piece::ArmR,
            "the elbow is not where one can be",
        ),
        (
            FOREARM.contains(&forearm) && forearm - lengths.arm <= LONGER,
            Piece::ForeR,
            "the microphone is not where a hand can have it",
        ),
        (
            LEG.contains(&lengths.leg),
            Piece::LegR,
            "the floor is not where a leg can get to",
        ),
    ];
    match checks.into_iter().find(|(fine, ..)| !fine) {
        Some((_, piece, why)) => Err(Told::character(Fault::Point, Some(piece), why)),
        None => Ok(()),
    }
}

struct Lengths {
    arm: f64,
    aside: f64,
    leg: f64,
    mic: Spot,
}

impl Lengths {
    fn new(joints: &Joints) -> Self {
        let from = |piece: Piece, to: Point| Spot::from(to, piece.cell().joint, 1.0);
        let elbow = from(Piece::ArmR, joints.elbow);
        Self {
            arm: elbow.y,
            aside: elbow.x,
            leg: from(Piece::LegR, joints.floor).y,
            mic: from(Piece::ForeR, joints.mic),
        }
    }
}

impl<'a> Character<'a> {
    pub fn new(data: &'a Data, places: &[Place]) -> Self {
        let Data {
            name,
            author,
            license,
            face,
            joints,
        } = data;
        let hip = |to: Point| Spot::from(to, Piece::Torso.cell().joint, 1.0);
        let neck = |to: Point| Spot::from(to, Piece::Head.cell().joint, FACE);
        let Face {
            ink,
            white,
            iris,
            brow,
            lips,
            tongue,
            eye: [w, h],
        } = face;
        let Lengths { arm, leg, mic, .. } = Lengths::new(joints);
        Self {
            name,
            author,
            license,
            tall: TALL,
            pieces: places
                .iter()
                .map(|place| (place.piece, shape(place)))
                .collect(),
            joints: Body {
                neck: hip(joints.neck),
                shoulder_l: hip(joints.shoulder_l),
                shoulder_r: hip(joints.shoulder_r),
                hip_l: hip(joints.hip_l),
                hip_r: hip(joints.hip_r),
            },
            arm,
            leg,
            mic,
            face: Drawn {
                scale: FACE,
                eyes: joints.eyes.map(neck),
                mouth: neck(joints.mouth),
                eye: Eye { w: *w, h: *h },
                ink,
                white,
                iris,
                brow,
                lips,
                tongue,
            },
        }
    }
}

fn shape(place: &Place) -> Shape {
    let Place {
        area, pivot, flip, ..
    } = *place;
    Shape {
        x: area.x,
        y: area.y,
        w: area.w,
        h: area.h,
        scale: SCALE,
        pivot: Spot {
            x: pivot.x,
            y: pivot.y,
        },
        flip,
    }
}

fn by_name<S: Serializer>(pieces: &[(Piece, Shape)], serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_map(pieces.iter().map(|(piece, shape)| (piece, shape)))
}

/// Two decimals are enough, and a whole number goes without them.
fn short<S: Serializer>(value: &f64, serializer: S) -> Result<S::Ok, S::Error> {
    let value = (value * 100.0).round() / 100.0;
    if value.fract() == 0.0 {
        // They are all smaller than the sheet.
        serializer.serialize_i64(value as i64)
    } else {
        serializer.serialize_f64(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::characters::cells::Area;
    use crate::characters::data;
    use serde_json::{Value, json};

    fn data(points: Value) -> Data {
        let data = json!({
            "version": 1, "name": "Luna", "author": "Ana", "license": "CC-BY-4.0",
            "face": {
                "ink": "#2a1840", "white": "#fffaf0", "iris": "#6b3fb0", "brow": "#3b2358",
                "lips": "#5a1f3f", "tongue": "#ee7f7a", "eye": [19, 27.5]
            },
            "points": points
        });
        data::read(data.to_string().as_bytes()).unwrap()
    }

    /// The same shape as the files of the characters that come with ymd.
    #[test]
    fn says_it_as_ymd_reads_it() {
        let place = |piece, flip| Place {
            piece,
            area: Area::new(10, 0, 146, 32),
            pivot: Point { x: 73.0, y: 6.5 },
            flip,
        };
        let data = data(json!({}));
        let places = [place(Piece::LegR, false), place(Piece::LegL, true)];
        let said = serde_json::to_string(&Character::new(&data, &places)).unwrap();
        assert_eq!(
            said,
            concat!(
                r#"{"name":"Luna","author":"Ana","license":"CC-BY-4.0","tall":1130,"#,
                r#""pieces":{"legR":{"x":10,"y":0,"w":146,"h":32,"scale":2,"pivot":{"x":73,"y":6.5}},"#,
                r#""legL":{"x":10,"y":0,"w":146,"h":32,"scale":2,"pivot":{"x":73,"y":6.5},"flip":true}},"#,
                r#""joints":{"neck":{"x":4,"y":-331},"shoulderL":{"x":-99,"y":-307},"#,
                r#""shoulderR":{"x":103,"y":-307},"hipL":{"x":-60,"y":17},"hipR":{"x":58,"y":17}},"#,
                r#""arm":175,"leg":365,"mic":{"x":42,"y":-275},"#,
                r#""face":{"scale":0.86,"eyes":[{"x":-20.93,"y":-174.42},{"x":62.79,"y":-174.42}],"#,
                r#""mouth":{"x":20.93,"y":-102.33},"eye":{"w":19,"h":27.5},"#,
                r##""ink":"#2a1840","white":"#fffaf0","iris":"#6b3fb0","brow":"#3b2358","##,
                r##""lips":"#5a1f3f","tongue":"#ee7f7a"}}"##,
            )
        );
    }

    #[test]
    fn a_body_has_to_be_possible() {
        assert_eq!(check(&data(json!({})).joints), Ok(()));
        for (points, piece) in [
            (json!({ "elbow": [200, 834] }), Piece::ArmR),
            (json!({ "elbow": [200, 976] }), Piece::ArmR),
            (json!({ "elbow": [200, 650] }), Piece::ArmR),
            (json!({ "elbow": [261, 905] }), Piece::ArmR),
            (json!({ "elbow": [139, 905] }), Piece::ArmR),
            (json!({ "mic": [1000, 1190] }), Piece::ForeR),
            (json!({ "mic": [1000, 1025] }), Piece::ForeR),
            (json!({ "mic": [1000, 801] }), Piece::ForeR),
            // Both can be, but not in the same arm.
            (
                json!({ "mic": [1000, 850], "elbow": [200, 850] }),
                Piece::ForeR,
            ),
            (json!({ "floor": [1352, 308] }), Piece::LegR),
            (json!({ "floor": [1352, 602] }), Piece::LegR),
            (json!({ "floor": [1352, 10] }), Piece::LegR),
            (
                json!({ "shoulderL": [999, 193], "shoulderR": [797, 193] }),
                Piece::Torso,
            ),
            (
                json!({ "hipL": [954, 517], "hipR": [836, 517] }),
                Piece::Torso,
            ),
        ] {
            let flaw = check(&data(points.clone()).joints)
                .unwrap_err()
                .flaw
                .unwrap();
            assert_eq!(
                (flaw.why, flaw.piece),
                (Fault::Point, Some(piece)),
                "{points}"
            );
        }
        for points in [
            json!({ "elbow": [260, 835], "mic": [1000, 1024], "floor": [1200, 309] }),
            json!({ "elbow": [140, 975], "mic": [1000, 802], "floor": [1590, 601] }),
        ] {
            assert_eq!(check(&data(points).joints), Ok(()));
        }
    }
}
