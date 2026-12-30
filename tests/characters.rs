//! The characters that people draw, as ymd gives them to the program: folders that can have
//! anything inside. What is painted here is made of boxes.
//!
//! `YMD_KARAOKE_BIN` tests another copy of the program, such as the one of a package.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use ymd_karaoke::characters::cells::{Area, HEIGHT, Piece, WIDTH};
use ymd_karaoke::characters::pixels::{Picture, Pixel};
use ymd_karaoke::characters::{Clean, clean, picture};

const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
const FILES: [&str; 3] = ["character.json", "sheet.png", "small.png"];

/// A folder of a test, gone when it ends.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("character {} «{n}» ñ 歌", std::process::id());
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }

    /// With what somebody painted.
    fn with(data: &Value, sheet: &[u8]) -> Self {
        let folder = Self::new();
        folder.write("character.json", data.to_string().as_bytes());
        folder.write("sheet.png", sheet);
        folder
    }

    fn write(&self, name: &str, body: &[u8]) {
        std::fs::write(self.0.join(name), body).unwrap();
    }

    fn read(&self, name: &str) -> Vec<u8> {
        std::fs::read(self.0.join(name)).unwrap()
    }

    fn names(&self) -> Vec<String> {
        let entries = std::fs::read_dir(&self.0).unwrap();
        let names = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap());
        let mut names: Vec<_> = names.collect();
        names.sort();
        names
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

/// Runs the program, and gives its last line and whether it went well.
fn run(word: &str, paths: &[(&str, &Path)]) -> (Value, bool) {
    let built = env!("CARGO_BIN_EXE_ymd-karaoke");
    let program = std::env::var_os("YMD_KARAOKE_BIN").map_or_else(|| built.into(), PathBuf::from);
    let mut command = Command::new(program);
    command.args([word, "--protocol", "1"]);
    for (name, path) in paths {
        command.arg(name).arg(path);
    }
    let output = command.stdin(Stdio::null()).output().unwrap();
    let said = String::from_utf8(output.stdout).unwrap();
    let mut lines = said.lines().map(|line| serde_json::from_str(line).unwrap());
    let ready: Value = lines.next().unwrap();
    assert_eq!(ready, json!({ "type": "ready", "protocol": 1 }));
    (lines.next_back().unwrap(), output.status.success())
}

/// Gives a folder to the program, and says what it leaves.
fn shown(drawn: &Folder) -> Folder {
    let out = Folder::new();
    let (last, fine) = run("character", &[("--in", &drawn.0), ("--out", &out.0)]);
    assert_eq!(last, json!({ "type": "done" }));
    assert!(fine);
    assert_eq!(out.names(), FILES);
    out
}

/// What the program says of a folder that it refuses: why, and in which piece.
fn refused(drawn: &Folder) -> (String, Option<String>) {
    let out = Folder::new();
    let (last, fine) = run("character", &[("--in", &drawn.0), ("--out", &out.0)]);
    assert!(!fine, "{last}");
    assert_eq!(
        (&last["type"], &last["kind"]),
        (&json!("error"), &json!("character"))
    );
    assert_eq!(out.names(), [""; 0]);
    let text = |name: &str| {
        last.get(name)
            .map(|value| value.as_str().unwrap().to_owned())
    };
    (text("why").unwrap(), text("piece"))
}

fn why(drawn: &Folder) -> String {
    refused(drawn).0
}

fn data() -> Value {
    json!({
        "version": 1, "name": "Luna", "author": "Ana", "license": "CC-BY-4.0",
        "face": {
            "ink": "#2a1840", "white": "#fffaf0", "iris": "#6b3fb0", "brow": "#3b2358",
            "lips": "#5a1f3f", "tongue": "#ee7f7a", "eye": [19, 27]
        }
    })
}

fn paint(sheet: &mut Picture, area: Area, color: Pixel) {
    let Area { x, y, w, h } = area;
    let pixels = vec![color; w * h];
    sheet.put(&Picture { w, h, pixels }, x, y);
}

/// Somebody made of boxes, that are larger than a joint and smaller than a cell.
fn boxes() -> Picture {
    let mut sheet = Picture::blank(WIDTH, HEIGHT);
    for (i, piece) in Piece::ALL.into_iter().enumerate() {
        let cell = piece.cell().area;
        let color = [30 * u8::try_from(i).unwrap(), 90, 200, 255];
        let inside = Area::new(cell.x + 40, cell.y + 30, cell.w - 80, cell.h - 60);
        paint(&mut sheet, inside, color);
    }
    sheet
}

fn png(picture: &Picture) -> Vec<u8> {
    picture::write(picture).unwrap()
}

fn chunk(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut chunk = u32::try_from(body.len()).unwrap().to_be_bytes().to_vec();
    chunk.extend(name);
    chunk.extend(body);
    chunk.extend(sum(&chunk[4..]).to_be_bytes());
    chunk
}

fn sum(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(u32::MAX, |sum, byte| {
        (0..8).fold(sum ^ u32::from(*byte), |sum, _| {
            (sum >> 1) ^ if sum & 1 == 1 { 0xedb8_8320 } else { 0 }
        })
    })
}

/// Where each chunk of a file begins, its name, and how long its body is.
fn chunks(file: &[u8]) -> Vec<(usize, [u8; 4], usize)> {
    assert!(file.starts_with(SIGNATURE));
    let (mut at, mut found) = (SIGNATURE.len(), Vec::new());
    while at < file.len() {
        let four = |at: usize| <[u8; 4]>::try_from(&file[at..at + 4]).unwrap();
        let long = usize::try_from(u32::from_be_bytes(four(at))).unwrap();
        found.push((at, four(at + 4), long));
        at += long + 12;
    }
    found
}

fn names(file: &[u8]) -> Vec<String> {
    let names = chunks(file).into_iter().map(|(_, name, _)| name);
    names
        .map(|name| String::from_utf8(name.to_vec()).unwrap())
        .collect()
}

/// The size that the header of a file says.
fn size(file: &[u8]) -> (u32, u32) {
    let four = |at: usize| u32::from_be_bytes(file[at..at + 4].try_into().unwrap());
    (four(16), four(20))
}

#[test]
fn a_character_is_only_pictures() {
    let drawn = Folder::with(&data(), &png(&boxes()));
    // Whatever else is in the folder is not looked at, nor goes on.
    drawn.write("run.exe", b"MZ");
    drawn.write("small.png", b"another one");
    drawn.write("gallery.json", b"{}");
    let out = shown(&drawn);
    assert_eq!(names(&out.read("sheet.png")), ["IHDR", "IDAT", "IEND"]);
    let small = names(&out.read("small.png"));
    assert_eq!(small, ["IHDR", "PLTE", "tRNS", "IDAT", "IEND"]);
    let (w, h) = size(&out.read("sheet.png"));
    assert!(w <= 1024 && h <= 1024);
    assert_eq!(size(&out.read("small.png")), (w / 2, h / 2));
    let shown: Value = serde_json::from_slice(&out.read("character.json")).unwrap();
    let mut fields: Vec<_> = shown.as_object().unwrap().keys().collect();
    fields.sort();
    assert_eq!(
        fields,
        [
            "arm", "author", "face", "joints", "leg", "license", "mic", "name", "pieces", "tall"
        ]
    );
    assert_eq!(shown["pieces"].as_object().unwrap().len(), 8);

    let sheet = png(&boxes());
    for file in ["sheet.png", "character.json"] {
        let drawn = Folder::with(&data(), &sheet);
        std::fs::remove_file(drawn.0.join(file)).unwrap();
        assert_eq!(why(&drawn), "missing");
        std::fs::create_dir(drawn.0.join(file)).unwrap();
        assert_eq!(why(&drawn), "missing");
    }
    for other in [
        &b"<svg xmlns=\"http://www.w3.org/2000/svg\" onload=\"alert(1)\"/>"[..],
        b"RIFF\x24\0\0\0WEBPVP8 ",
        b"",
    ] {
        assert_eq!(why(&Folder::with(&data(), other)), "format");
    }
    let mut more = data();
    more["script"] = json!("alert(1)");
    assert_eq!(why(&Folder::with(&more, &sheet)), "data");
}

/// It is false if this computer does not let who runs the tests make one.
fn link(to: &Path, at: &Path) -> bool {
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, at).unwrap();
    #[cfg(windows)]
    if let Err(error) = std::os::windows::fs::symlink_file(to, at) {
        // In Windows only an administrator can, or a computer for developers.
        assert_eq!(error.raw_os_error(), Some(1314), "{error}");
        eprintln!("links are not tested: {error}");
        return false;
    }
    true
}

#[test]
fn a_link_is_not_followed() {
    // What is at the other end is right, so only the link can be wrong.
    let far = Folder::with(&data(), &png(&boxes()));
    for file in ["sheet.png", "character.json"] {
        let drawn = Folder::with(&data(), &png(&boxes()));
        std::fs::remove_file(drawn.0.join(file)).unwrap();
        if link(&far.0.join(file), &drawn.0.join(file)) {
            assert_eq!(why(&drawn), "missing");
        }
    }
}

#[test]
fn a_huge_picture_is_not_opened() {
    let start = Instant::now();
    let good = png(&boxes());
    let (_, _, header) = chunks(&good)[0];
    let after = SIGNATURE.len() + header + 12;
    let says = |w: u32, h: u32| {
        let body = [&w.to_be_bytes()[..], &h.to_be_bytes(), &[8, 6, 0, 0, 0]].concat();
        [SIGNATURE, &chunk(b"IHDR", &body)].concat()
    };
    assert_eq!(says(2048, 1280), good[..after]);

    let huge = [&says(60_000, 60_000), &good[after..]].concat();
    assert_eq!(why(&Folder::with(&data(), &huge)), "size");

    // Half a gigabyte of nothing, in a file that says that it is a sheet.
    let mut bomb = Vec::new();
    let mut encoder = png::Encoder::new(&mut bomb, 2048, 1 << 16);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header().unwrap();
    let mut lines = writer.stream_writer().unwrap();
    for _ in 0..1 << 16 {
        lines.write_all(&[0; 2048 * 4]).unwrap();
    }
    lines.finish().unwrap();
    writer.finish().unwrap();
    let bomb = [&says(2048, 1280), &bomb[after..]].concat();
    assert!(bomb.len() < 4 * 1024 * 1024, "{}", bomb.len());
    assert_eq!(why(&Folder::with(&data(), &bomb)), "format");

    // The whole file is fine, but it weighs too much.
    let text = chunk(b"tEXt", &vec![b'a'; 5 * 1024 * 1024]);
    let heavy = [&good[..after], &text, &good[after..]].concat();
    assert_eq!(why(&Folder::with(&data(), &heavy)), "size");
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
    let hidden = Area::new(4, 4, 20, 20);
    paint(&mut sheet, hidden, [83, 69, 67, 0]);
    paint(&mut sheet, Area::new(1700, 700, 20, 20), [83, 69, 67, 7]);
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
    let full = [
        &file[..body],
        &before,
        &file[body..end],
        &later,
        &file[end..],
    ]
    .concat();
    let out = shown(&Folder::with(&data(), &full));
    for name in FILES {
        // Not a byte is different, so nothing of it could be.
        assert!(out.read(name) == clean.read(name), "{name}");
    }
    let after = [&file, &b"SECRET"[..]].concat();
    assert_eq!(why(&Folder::with(&data(), &after)), "format");
    let after = [&file, &chunk(b"tEXt", secret)[..]].concat();
    assert_eq!(why(&Folder::with(&data(), &after)), "format");
}

#[test]
fn it_says_what_is_wrong() {
    let sheet = png(&boxes());
    let named = |(why, piece): (&str, Option<&str>)| (why.to_owned(), piece.map(str::to_owned));

    let mut empty = boxes();
    let torso = Piece::Torso.cell().area;
    paint(&mut empty, torso, [0; 4]);
    let mut edge = boxes();
    paint(&mut edge, Area::new(1200, 700, 9, 9), [255; 4]);
    let mut outside = boxes();
    paint(&mut outside, Area::new(1700, 700, 9, 9), [255; 4]);
    for (sheet, expected) in [
        (empty, ("empty", Some("torso"))),
        (edge, ("edge", Some("foreL"))),
        (outside, ("outside", None)),
        (Picture::blank(WIDTH, HEIGHT), ("empty", Some("head"))),
        (Picture::blank(WIDTH, HEIGHT - 1), ("size", None)),
    ] {
        let drawn = Folder::with(&data(), &png(&sheet));
        assert_eq!(refused(&drawn), named(expected));
    }
    for (name, value, expected) in [
        ("license", json!("MIT"), ("data", None)),
        ("name", json!("   "), ("text", None)),
        ("author", json!("a".repeat(41)), ("text", None)),
        ("name", json!("Luna\u{202e}gnp"), ("text", None)),
        (
            "points",
            json!({ "mic": [10, 10] }),
            ("point", Some("foreR")),
        ),
        (
            "points",
            json!({ "floor": [1352, 91] }),
            ("point", Some("legR")),
        ),
    ] {
        let mut data = data();
        data[name] = value;
        assert_eq!(refused(&Folder::with(&data, &sheet)), named(expected));
    }
}

#[test]
fn the_template_is_a_sheet_to_paint() {
    let folder = Folder::new();
    let (last, fine) = run("template", &[("--out", &folder.0)]);
    assert_eq!((last, fine), (json!({ "type": "done" }), true));
    assert_eq!(folder.names(), ["character.json", "guide.png", "sheet.png"]);
    let sheet = picture::read(folder.read("sheet.png")).unwrap();
    assert!(sheet == Picture::blank(WIDTH, HEIGHT));
    let guide = folder.read("guide.png");
    assert_eq!(size(&guide), (2048, 1280));
    assert!(guide.len() < 80_000, "{}", guide.len());
    // It only needs a name, an author and the drawing.
    assert_eq!(why(&folder), "text");
    let mut data: Value = serde_json::from_slice(&folder.read("character.json")).unwrap();
    (data["name"], data["author"]) = (json!("Luna"), json!("Ana"));
    folder.write("character.json", data.to_string().as_bytes());
    assert_eq!(refused(&folder), ("empty".into(), Some("head".into())));
    folder.write("sheet.png", &png(&boxes()));
    shown(&folder);

    // What somebody painted is never lost.
    let (last, fine) = run("template", &[("--out", &folder.0)]);
    assert_eq!((&last["kind"], fine), (&json!("disk"), false));
    assert!(folder.read("sheet.png") == png(&boxes()));
    std::fs::remove_file(folder.0.join("sheet.png")).unwrap();
    std::fs::remove_file(folder.0.join("guide.png")).unwrap();
    let (last, _) = run("template", &[("--out", &folder.0)]);
    assert_eq!(last["kind"], "disk");
    assert_eq!(folder.names(), ["character.json"]);
    let painted = Folder::with(&data, &png(&boxes()));
    let paths = [("--in", &*painted.0), ("--out", &*painted.0)];
    let (last, fine) = run("character", &paths);
    assert_eq!((&last["kind"], fine), (&json!("disk"), false));
    assert_eq!(painted.names(), ["character.json", "sheet.png"]);
    assert!(painted.read("sheet.png") == png(&boxes()));
}

/// Numbers that are always the same.
struct Dice(u64);

impl Dice {
    fn below(&mut self, most: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        usize::try_from(self.0 >> 33).unwrap() % most
    }

    fn byte(&mut self) -> u8 {
        u8::try_from(self.below(256)).unwrap()
    }
}

/// A sheet of noise, with squares of a size. It does not get to the border of any cell.
fn noise(square: usize) -> Picture {
    let mut dice = Dice(1);
    let mut sheet = Picture::blank(WIDTH, HEIGHT);
    for piece in Piece::ALL {
        let cell = piece.cell().area;
        for y in (cell.y + 4..cell.y + cell.h - 4).step_by(square) {
            for x in (cell.x + 4..cell.x + cell.w - 4).step_by(square) {
                let color = [dice.byte(), dice.byte(), dice.byte(), 255];
                paint(&mut sheet, Area::new(x, y, square, square), color);
            }
        }
    }
    sheet
}

#[test]
fn a_new_sheet_is_never_heavy() {
    let drawn = Folder::with(&data(), &png(&noise(2)));
    let out = shown(&drawn);
    let sheet = out.read("sheet.png");
    assert!(sheet.len() <= 1_000_000, "{}", sheet.len());
    // What is simple keeps all of its colors.
    let out = shown(&Folder::with(&data(), &png(&noise(8))));
    assert_eq!(names(&out.read("sheet.png")), ["IHDR", "IDAT", "IEND"]);
}

/// Whatever comes, the program ends by itself, and what it leaves is always a character.
#[test]
fn a_damaged_file_never_breaks_it() {
    let mut dice = Dice(7);
    let good = png(&boxes());
    let text = serde_json::to_vec_pretty(&data()).unwrap();
    let (mut fine, mut wrong) = (0, 0);
    for turn in 0..600 {
        let (mut file, mut text) = (good.clone(), text.clone());
        if turn % 6 == 0 {
            let at = dice.below(text.len());
            text[at] = dice.byte();
        } else {
            for _ in 0..=dice.below(3) {
                // Often at the start, where the sizes and the kinds are.
                let near = if dice.below(2) == 0 { 60 } else { file.len() };
                let at = dice.below(near.min(file.len()));
                match dice.below(4) {
                    0 => file.truncate(at.max(1)),
                    1 => file.insert(at, dice.byte()),
                    _ => file[at] = dice.byte(),
                }
            }
            if turn % 3 != 0 {
                // With its sums right, so that the damage gets further.
                sums(&mut file);
            }
        }
        match clean(&text, file) {
            Ok(Clean { sheet, small, data }) => {
                fine += 1;
                let (w, h) = size(&sheet);
                assert!(w <= 1024 && h <= 1024 && size(&small) == (w / 2, h / 2));
                assert_eq!(names(&sheet), ["IHDR", "IDAT", "IEND"]);
                let shown: Value = serde_json::from_slice(&data).unwrap();
                assert_eq!(shown["pieces"].as_object().unwrap().len(), 8);
            }
            Err(told) => {
                wrong += 1;
                assert!(told.flaw.is_some(), "{told:?}");
            }
        }
    }
    assert!(fine > 5 && wrong > 300, "{fine} {wrong}");
}

/// Writes again the sum of each chunk that is still whole.
fn sums(file: &mut [u8]) {
    let mut at = SIGNATURE.len();
    while let Some(long) = file.get(at..at + 4) {
        let long = usize::try_from(u32::from_be_bytes(long.try_into().unwrap())).unwrap();
        let end = at + 8 + long;
        if end + 4 > file.len() {
            break;
        }
        let new = sum(&file[at + 4..end]);
        file[end..end + 4].copy_from_slice(&new.to_be_bytes());
        at = end + 4;
    }
}
