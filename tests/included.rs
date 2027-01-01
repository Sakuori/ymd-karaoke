//! The drawings that come with Karaoke, as ymd asks for them.

use serde_json::json;

mod drawn;
use drawn::{Folder, run};

pub const KIND: &str = "art";
pub const FILES: [&str; 11] = [
    "amate.webp",
    "kiri.webp",
    "patio-drape.webp",
    "patio-props.webp",
    "patio-sky.webp",
    "terrace-drape.webp",
    "terrace-props.webp",
    "terrace-sky.webp",
    "theater-drape.webp",
    "theater-props.webp",
    "theater-sky.webp",
];

#[test]
fn the_eleven_drawings_are_left_as_they_are() {
    let folder = Folder::new();
    let (last, fine) = run("art", &[("--out", &folder.0)]);
    assert_eq!((last, fine), (json!({ "type": "done" }), true));
    assert_eq!(folder.names(), FILES);
    let mut all = 0;
    for name in FILES {
        let file = folder.read(name);
        assert_eq!((&file[..4], &file[8..12]), (&b"RIFF"[..], &b"WEBP"[..]));
        let said = u32::from_le_bytes(file[4..8].try_into().unwrap());
        assert_eq!(usize::try_from(said).unwrap() + 8, file.len(), "{name}");
        // Nothing of who drew it, nor of what it was drawn with.
        for extra in [b"EXIF", b"XMP ", b"ICCP"] {
            assert!(!file.windows(4).any(|four| four == extra), "{name}");
        }
        all += file.len();
    }
    // Everybody who sings downloads them.
    assert!(all < 300_000, "{all}");
}

/// What is already in the folder is of somebody.
#[test]
fn nothing_is_written_over() {
    let folder = Folder::new();
    folder.write("kiri.webp", b"mine");
    let (last, fine) = run("art", &[("--out", &folder.0)]);
    assert_eq!((&last["kind"], fine), (&json!("disk"), false));
    assert_eq!(folder.names(), ["kiri.webp"]);
    assert_eq!(folder.read("kiri.webp"), b"mine");
}
