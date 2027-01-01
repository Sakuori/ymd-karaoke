//! The stages that people draw, as ymd gives them to the program: folders that can have anything
//! inside. What is painted here is made of boxes.
//!
//! `YMD_KARAOKE_BIN` tests another copy of the program, such as the one of a package.

use std::io::Write;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use ymd_karaoke::drawings::pixels::{Area, Picture};
use ymd_karaoke::drawings::{Clean, picture};
use ymd_karaoke::stages::cells::{HEIGHT, Piece, Reach, Side, WIDTH};
use ymd_karaoke::stages::{CANVAS, clean};

mod drawn;

use drawn::{
    Dice, Folder, SIGNATURE, chunk, chunks, link, names, paint, png, refused, run, size, sums, why,
};

const KIND: &str = "stage";
const FILES: [&str; 3] = ["sheet.png", "small.png", "stage.json"];

fn data() -> Value {
    json!({ "version": 1, "name": "Arrecife", "author": "Ana", "license": "CC-BY-4.0" })
}

/// All that can be painted of a piece when it is this far from the borders where it has nothing to
/// do.
fn inside(piece: Piece, far: usize) -> Area {
    let Area { x, y, w, h } = piece.cell();
    let [left, top, right, bottom] = Side::ALL.map(|side| match piece.reach() {
        Reach::Whole => 0,
        Reach::To(sides) if sides.contains(&side) => 0,
        Reach::To(_) | Reach::Inside => far,
    });
    Area::new(x + left, y + top, w - left - right, h - top - bottom)
}

/// A stage made of boxes.
fn boxes() -> Picture {
    let mut sheet = Picture::blank(WIDTH, HEIGHT);
    for (i, piece) in Piece::ALL.into_iter().enumerate() {
        let color = [20 * u8::try_from(i).unwrap(), 90, 200, 255];
        paint(&mut sheet, inside(piece, 30), color);
    }
    sheet
}

/// What every stage that is left has, whatever somebody painted.
fn is_a_stage(clean: &Clean) {
    let (w, h) = size(&clean.sheet);
    assert!(w <= 2048 && h <= 2048 && w % 2 == 0 && h % 2 == 0);
    assert_eq!(size(&clean.small), (w / 2, h / 2));
    for (file, heaviest, colors) in [(&clean.sheet, 1_000_000, 256), (&clean.small, 100_000, 128)] {
        assert!(file.len() <= heaviest, "{}", file.len());
        assert_eq!(names(file), ["IHDR", "PLTE", "tRNS", "IDAT", "IEND"]);
        let (_, _, palette) = chunks(file)[1];
        assert!(palette <= colors * 3, "{palette}");
    }
    let shown: Value = serde_json::from_slice(&clean.data).unwrap();
    let mut fields: Vec<_> = shown.as_object().unwrap().keys().collect();
    fields.sort();
    assert_eq!(fields, ["author", "license", "name", "pieces"]);
    let pieces = shown["pieces"].as_object().unwrap();
    assert_eq!(pieces.len(), 11);
    for (name, place) in pieces {
        let [x, y, wide, high] =
            ["x", "y", "w", "h"].map(|side| u32::try_from(place[side].as_u64().unwrap()).unwrap());
        assert!(
            [x, y, wide, high].iter().all(|side| side % 2 == 0),
            "{name}"
        );
        assert!(
            wide > 0 && high > 0 && x + wide <= w && y + high <= h,
            "{name}"
        );
    }
    assert_eq!(
        (&pieces["sky"]["w"], &pieces["sky"]["h"]),
        (&json!(1060), &json!(596))
    );
    let curtain = (&pieces["curtain"]["w"], &pieces["curtain"]["h"]);
    assert_eq!(curtain, (&json!(432), &json!(540)));
}

fn shown(drawn: &Folder) -> Clean {
    let out = drawn::shown(drawn);
    let clean = Clean {
        sheet: out.read("sheet.png"),
        small: out.read("small.png"),
        data: out.read("stage.json"),
    };
    is_a_stage(&clean);
    clean
}

#[test]
fn a_stage_is_only_pictures() {
    let drawn = Folder::with(&data(), &png(&boxes()));
    // Whatever else is in the folder is not looked at, nor goes on.
    drawn.write("run.exe", b"MZ");
    drawn.write("small.png", b"another one");
    drawn.write("character.json", b"{}");
    let clean = shown(&drawn);
    let order = [
        "sky", "curtain", "side", "valance", "floor", "bloom", "branch", "lampA", "lampB",
        "petalA", "petalB",
    ];
    let text = String::from_utf8(clean.data).unwrap();
    let places = order.map(|name| text.find(&format!("\"{name}\":{{\"x\":")).unwrap());
    assert!(places.is_sorted());
    assert!(
        text.starts_with(r#"{"name":"Arrecife","author":"Ana","license":"CC-BY-4.0","pieces":{"#)
    );

    let sheet = png(&boxes());
    for file in ["sheet.png", "stage.json"] {
        let drawn = Folder::with(&data(), &sheet);
        std::fs::remove_file(drawn.0.join(file)).unwrap();
        assert_eq!(why(&drawn), "missing");
        std::fs::create_dir(drawn.0.join(file)).unwrap();
        assert_eq!(why(&drawn), "missing");
        // What is at the other end is right, so only the link can be wrong.
        let (far, drawn) = (Folder::with(&data(), &sheet), Folder::with(&data(), &sheet));
        std::fs::remove_file(drawn.0.join(file)).unwrap();
        if link(&far.0.join(file), &drawn.0.join(file)) {
            assert_eq!(why(&drawn), "missing");
        }
    }
    let mut more = data();
    more["script"] = json!("alert(1)");
    assert_eq!(why(&Folder::with(&more, &sheet)), "data");
}

#[test]
fn a_huge_sheet_is_not_opened() {
    let start = Instant::now();
    let good = png(&boxes());
    let (_, _, header) = chunks(&good)[0];
    let after = SIGNATURE.len() + header + 12;
    let says = |w: u32, h: u32| {
        let body = [&w.to_be_bytes()[..], &h.to_be_bytes(), &[8, 6, 0, 0, 0]].concat();
        [SIGNATURE, &chunk(b"IHDR", &body)].concat()
    };
    assert_eq!(says(2560, 1600), good[..after]);
    // Neither a huge one nor the one of a character.
    for (w, h) in [(60_000, 60_000), (2048, 1280), (1600, 2560)] {
        let other = [&says(w, h), &good[after..]].concat();
        assert_eq!(why(&Folder::with(&data(), &other)), "size");
    }

    // More than half a gigabyte of nothing, in a file that says that it is a sheet.
    let mut bomb = Vec::new();
    let mut encoder = png::Encoder::new(&mut bomb, 2560, 1 << 16);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header().unwrap();
    let mut lines = writer.stream_writer().unwrap();
    for _ in 0..1 << 16 {
        lines.write_all(&[0; 2560 * 4]).unwrap();
    }
    lines.finish().unwrap();
    writer.finish().unwrap();
    let bomb = [&says(2560, 1600), &bomb[after..]].concat();
    assert!(bomb.len() < 8 * 1024 * 1024, "{}", bomb.len());
    assert_eq!(why(&Folder::with(&data(), &bomb)), "format");

    // The whole file is fine, and it can weigh 8 MB and no more.
    let [(at, ..), .., (end, ..)] = chunks(&good)[1..] else {
        panic!("it has a picture and an end");
    };
    let of = |heavy: usize| {
        let text = chunk(b"tEXt", &vec![b'a'; heavy - good.len() - 12]);
        [&good[..at], &text, &good[at..end], &good[end..]].concat()
    };
    shown(&Folder::with(&data(), &of(8 * 1024 * 1024)));
    assert_eq!(
        why(&Folder::with(&data(), &of(8 * 1024 * 1024 + 1))),
        "size"
    );
    let mut long = data();
    long["name"] = json!("a".repeat(8 * 1024));
    assert_eq!(why(&Folder::with(&long, &good)), "size");
    // ymd waits 10 s for one, and a computer that is busy has five here.
    assert!(start.elapsed() < Duration::from_secs(50));
}

#[test]
fn nothing_of_the_file_is_left() {
    let clean = shown(&Folder::with(&data(), &png(&boxes())));

    // The color of what is clear, and what is almost clear, can tell something too.
    let mut sheet = boxes();
    paint(&mut sheet, Area::new(1204, 904, 20, 20), [83, 69, 67, 0]);
    paint(&mut sheet, Area::new(2100, 1300, 20, 20), [83, 69, 67, 7]);
    let file = png(&sheet);
    let [_, (body, ..), .., (end, ..)] = chunks(&file)[..] else {
        panic!("it has a header, a picture and an end");
    };
    let secret = b"Comment\0SECRET SECRET SECRET";
    let before = [
        b"iCCP", b"tEXt", b"iTXt", b"zTXt", b"eXIf", b"gAMA", b"prVt",
    ];
    let before = before.map(|name| chunk(name, secret)).concat();
    let later = [chunk(b"tEXt", secret), chunk(b"teSt", secret)].concat();
    let parts = [
        &file[..body],
        &before,
        &file[body..end],
        &later,
        &file[end..],
    ];
    let out = shown(&Folder::with(&data(), &parts.concat()));
    // Not a byte is different, so nothing of it could be.
    assert!(out.sheet == clean.sheet && out.small == clean.small && out.data == clean.data);
    let after = [&file, &b"SECRET"[..]].concat();
    assert_eq!(why(&Folder::with(&data(), &after)), "format");
}

/// Each one of the nine faults, as ymd gets them.
#[test]
fn it_says_what_is_wrong() {
    let good = png(&boxes());
    let with = |area: Area, color| {
        let mut sheet = boxes();
        paint(&mut sheet, area, color);
        png(&sheet)
    };
    let named = |name: &str, value: &str| {
        let mut data = data();
        data[name] = json!(value);
        data
    };
    let ink = [20, 30, 40, 255];
    let lamp = Piece::LampB.cell();
    let floor = Piece::Floor.cell();
    let high = Picture::blank(WIDTH, HEIGHT - 1);
    let mut seen = Vec::new();
    for (data, sheet, expected, piece) in [
        (data(), b"GIF89a".to_vec(), "format", None),
        (data(), png(&high), "size", None),
        (data(), with(lamp, [0; 4]), "empty", Some("lampB")),
        (
            data(),
            png(&Picture::blank(WIDTH, HEIGHT)),
            "empty",
            Some("sky"),
        ),
        (
            data(),
            with(Area::new(lamp.x + 99, lamp.y + 3, 9, 9), ink),
            "edge",
            Some("lampB"),
        ),
        (
            data(),
            with(Area::new(2100, 1300, 9, 9), ink),
            "outside",
            None,
        ),
        (named("license", "MIT"), good.clone(), "data", None),
        (named("name", "   "), good.clone(), "text", None),
        (named("author", &"a".repeat(41)), good.clone(), "text", None),
        (
            data(),
            with(Area::new(900, 500, 1, 1), [20, 30, 40, 200]),
            "gap",
            Some("sky"),
        ),
        (
            data(),
            with(Area::new(floor.x, floor.y, 4, floor.h), [0; 4]),
            "gap",
            Some("floor"),
        ),
    ] {
        let said = refused(&Folder::with(&data, &sheet));
        assert_eq!(said, (expected.to_owned(), piece.map(str::to_owned)));
        seen.push(expected);
    }
    seen.push("missing");
    assert_eq!(why(&Folder::new()), "missing");
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen.len(), 9);
    // The data go first, and nothing of them is said again.
    let out = Folder::new();
    let wrong = Folder::with(&named("private", "yes"), b"");
    let (last, _) = run(KIND, &[("--in", &wrong.0), ("--out", &out.0)]);
    assert_eq!(last["why"], "data");
    assert!(!last.to_string().contains("private"), "{last}");
}

#[test]
fn the_template_is_a_sheet_to_paint() {
    let folder = Folder::new();
    let (last, fine) = run("stage-template", &[("--out", &folder.0)]);
    assert_eq!((last, fine), (json!({ "type": "done" }), true));
    assert_eq!(folder.names(), ["guide.png", "sheet.png", "stage.json"]);
    let sheet = picture::read(&CANVAS, folder.read("sheet.png")).unwrap();
    assert!(sheet == Picture::blank(WIDTH, HEIGHT));
    let guide = folder.read("guide.png");
    assert_eq!(size(&guide), (2560, 1600));
    assert!(guide.len() < 250_000, "{}", guide.len());
    // It only needs a name, an author and the drawing.
    let mut data: Value = serde_json::from_slice(&folder.read("stage.json")).unwrap();
    assert_eq!((&data["name"], &data["author"]), (&json!(""), &json!("")));
    assert_eq!(why(&folder), "text");
    (data["name"], data["author"]) = (json!("Arrecife"), json!("Ana"));
    folder.write("stage.json", data.to_string().as_bytes());
    assert_eq!(refused(&folder), ("empty".into(), Some("sky".into())));
    folder.write("sheet.png", &png(&boxes()));
    shown(&folder);

    // What somebody painted is never lost.
    let (last, fine) = run("stage-template", &[("--out", &folder.0)]);
    assert_eq!((&last["kind"], fine), (&json!("disk"), false));
    let (last, fine) = run(KIND, &[("--in", &folder.0), ("--out", &folder.0)]);
    assert_eq!((&last["kind"], fine), (&json!("disk"), false));
    assert!(folder.read("sheet.png") == png(&boxes()));
    assert_eq!(folder.names(), ["guide.png", "sheet.png", "stage.json"]);
}

/// The worst that can come: noise in all that can be painted.
#[test]
fn a_new_sheet_is_never_heavy() {
    for square in [2, 4] {
        let mut dice = Dice(1);
        let mut sheet = Picture::blank(WIDTH, HEIGHT);
        for piece in Piece::ALL {
            let Area { x, y, w, h } = inside(piece, 4);
            let (right, bottom) = (x + w, y + h);
            for y in (y..bottom).step_by(square) {
                for x in (x..right).step_by(square) {
                    let color = [dice.byte(), dice.byte(), dice.byte(), 255];
                    let (w, h) = (square.min(right - x), square.min(bottom - y));
                    paint(&mut sheet, Area::new(x, y, w, h), color);
                }
            }
        }
        let start = Instant::now();
        let text = data().to_string();
        is_a_stage(&clean(text.as_bytes(), png(&sheet)).unwrap());
        // ymd waits 10 s.
        assert!(start.elapsed() < Duration::from_secs(30));
    }
}

/// Whatever comes, the program ends by itself, and what it leaves is always a stage.
#[test]
fn a_damaged_file_never_breaks_it() {
    let mut dice = Dice(7);
    let good = png(&boxes());
    let text = serde_json::to_vec_pretty(&data()).unwrap();
    let (mut fine, mut wrong) = (0, 0);
    for turn in 0..300 {
        let (mut file, mut text) = (good.clone(), text.clone());
        if turn % 6 == 0 {
            let at = dice.below(text.len());
            text[at] = dice.byte();
        } else {
            // Often at the start, where the sizes and the kinds are.
            let near = if dice.below(2) == 0 { 60 } else { file.len() };
            let at = dice.below(near.min(file.len()));
            match dice.below(4) {
                0 => file.truncate(at.max(1)),
                1 => file.insert(at, dice.byte()),
                _ => file[at] = dice.byte(),
            }
            if turn % 3 != 0 {
                // With its sums right, so that the damage gets further.
                sums(&mut file);
            }
        }
        match clean(&text, file) {
            Ok(clean) => {
                fine += 1;
                is_a_stage(&clean);
            }
            Err(told) => {
                wrong += 1;
                assert!(told.flaw.is_some(), "{told:?}");
            }
        }
    }
    assert!(fine > 5 && wrong > 100, "{fine} {wrong}");
}
