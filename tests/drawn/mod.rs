//! What the tests of the characters and of the stages share: folders that can have anything inside,
//! pictures that are made of boxes, and files that are damaged. Each one says what it tests in its
//! `KIND` and its `FILES`.

// Each one uses a part of it.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

use serde_json::{Value, json};
use ymd_karaoke::drawings::picture;
use ymd_karaoke::drawings::pixels::{Area, Picture, Pixel};

use crate::{FILES, KIND};

pub const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

/// A folder of a test, gone when it ends.
pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("{KIND} {} «{n}» ñ 歌", std::process::id());
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }

    /// With what somebody painted.
    pub fn with(data: &Value, sheet: &[u8]) -> Self {
        let folder = Self::new();
        folder.write(&format!("{KIND}.json"), data.to_string().as_bytes());
        folder.write("sheet.png", sheet);
        folder
    }

    pub fn write(&self, name: &str, body: &[u8]) {
        std::fs::write(self.0.join(name), body).unwrap();
    }

    pub fn read(&self, name: &str) -> Vec<u8> {
        std::fs::read(self.0.join(name)).unwrap()
    }

    pub fn names(&self) -> Vec<String> {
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
pub fn run(word: &str, paths: &[(&str, &Path)]) -> (Value, bool) {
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
pub fn shown(drawn: &Folder) -> Folder {
    let out = Folder::new();
    let (last, fine) = run(KIND, &[("--in", &drawn.0), ("--out", &out.0)]);
    assert_eq!(last, json!({ "type": "done" }));
    assert!(fine);
    assert_eq!(out.names(), FILES);
    out
}

/// What the program says of a folder that it refuses: why, and in which piece.
pub fn refused(drawn: &Folder) -> (String, Option<String>) {
    let out = Folder::new();
    let (last, fine) = run(KIND, &[("--in", &drawn.0), ("--out", &out.0)]);
    assert!(!fine, "{last}");
    assert_eq!(
        (&last["type"], &last["kind"]),
        (&json!("error"), &json!(KIND))
    );
    assert_eq!(out.names(), [""; 0]);
    let text = |name: &str| {
        last.get(name)
            .map(|value| value.as_str().unwrap().to_owned())
    };
    (text("why").unwrap(), text("piece"))
}

pub fn why(drawn: &Folder) -> String {
    refused(drawn).0
}

pub fn paint(sheet: &mut Picture, area: Area, color: Pixel) {
    let Area { x, y, w, h } = area;
    let pixels = vec![color; w * h];
    sheet.put(&Picture { w, h, pixels }, x, y);
}

pub fn png(picture: &Picture) -> Vec<u8> {
    picture::write(picture).unwrap()
}

pub fn chunk(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut chunk = u32::try_from(body.len()).unwrap().to_be_bytes().to_vec();
    chunk.extend(name);
    chunk.extend(body);
    chunk.extend(sum(&chunk[4..]).to_be_bytes());
    chunk
}

pub fn sum(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(u32::MAX, |sum, byte| {
        (0..8).fold(sum ^ u32::from(*byte), |sum, _| {
            (sum >> 1) ^ if sum & 1 == 1 { 0xedb8_8320 } else { 0 }
        })
    })
}

/// Where each chunk of a file begins, its name, and how long its body is.
pub fn chunks(file: &[u8]) -> Vec<(usize, [u8; 4], usize)> {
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

pub fn names(file: &[u8]) -> Vec<String> {
    let names = chunks(file).into_iter().map(|(_, name, _)| name);
    names
        .map(|name| String::from_utf8(name.to_vec()).unwrap())
        .collect()
}

/// The size that the header of a file says.
pub fn size(file: &[u8]) -> (u32, u32) {
    let four = |at: usize| u32::from_be_bytes(file[at..at + 4].try_into().unwrap());
    (four(16), four(20))
}

/// It is false if this computer does not let who runs the tests make one.
pub fn link(to: &Path, at: &Path) -> bool {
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

/// Numbers that are always the same.
pub struct Dice(pub u64);

impl Dice {
    pub fn below(&mut self, most: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        usize::try_from(self.0 >> 33).unwrap() % most
    }

    pub fn byte(&mut self) -> u8 {
        u8::try_from(self.below(256)).unwrap()
    }
}

/// Writes again the sum of each chunk that is still whole.
pub fn sums(file: &mut [u8]) {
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
