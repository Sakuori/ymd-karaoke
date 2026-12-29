//! To try the program with your own voice, as ymd will use it: it prepares a song, plays it,
//! listens to you, and says how it went.
//!
//! `cargo run --release --example try`
//!
//! It starts the program itself and talks to it as `PROTOCOL.md` says. The song is made of
//! arithmetic: «Martinillo», which is of everybody. What you sing is not stored.

use std::error::Error;
use std::io::{BufRead, BufReader, Write, stdin, stdout};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitCode, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use ymd_karaoke::score::{Difficulty, Heard, Moment, Score, USUAL, Verdict, Word};

mod song;

use song::MARTINILLO;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

// What it says is in Spanish, as the song.
const HELP: &str = "\
cargo run --release --example try [-- OPCIONES]

  --voice 0.5       también suena la voz original, de 0 a 1
  --delay           antes mide el retraso de tu voz. Necesita los parlantes
  --delay-ms 80     usa este retraso
  --microphone ID   usa otro micrófono. --devices dice cuáles hay
  --output ID       usa otra salida
  --devices         solo dice qué micrófonos y salidas hay
  --pretend         nadie canta y nada suena: un archivo en vez del micrófono
";

#[derive(Default)]
struct Options {
    voice: Option<String>,
    delay: Option<String>,
    find_delay: bool,
    devices: Vec<String>,
    only_devices: bool,
    pretend: bool,
}

fn main() -> ExitCode {
    // This same file is also the program.
    let mut args = std::env::args_os().skip(1).peekable();
    let words = ["prepare", "sing", "delay", "devices"];
    if args
        .peek()
        .is_some_and(|arg| words.iter().any(|w| arg == w))
    {
        return ymd_karaoke::run(args);
    }
    match options().and_then(|options| options.map_or(Ok(()), |options| all(&options))) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("\n{error}");
            ExitCode::FAILURE
        }
    }
}

fn options() -> Result<Option<Options>> {
    let mut options = Options::default();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(format!("a {arg} le falta su valor"));
        match arg.as_str() {
            "--voice" => options.voice = Some(value()?),
            "--delay" => options.find_delay = true,
            "--delay-ms" => options.delay = Some(value()?),
            "--microphone" | "--output" => {
                let value = value()?;
                options.devices.extend([arg, value]);
            }
            "--devices" => options.only_devices = true,
            "--pretend" => options.pretend = true,
            _ => {
                print!("{HELP}");
                return Ok(None);
            }
        }
    }
    Ok(Some(options))
}

fn all(options: &Options) -> Result<()> {
    if options.only_devices {
        let mut program = Program::start("devices", &[])?;
        let line = program.next()?;
        for (side, title) in [("microphones", "Micrófonos"), ("outputs", "Salidas")] {
            println!("{title}:");
            for device in line[side].as_array().into_iter().flatten() {
                let default = if device["default"] == true {
                    " (el del sistema)"
                } else {
                    ""
                };
                println!("  {}{default}\n    {}", device["name"], device["id"]);
            }
        }
        return Ok(());
    }

    let folder = Path::new("try-song");
    prepare(folder)?;
    let mut devices = options.devices.clone();
    if options.pretend {
        let file = folder.join("microphone.pcm");
        let file = file.into_os_string().into_string();
        let file = file.map_err(|_| "la carpeta tiene un nombre que no se puede usar")?;
        devices = [
            ["--output", "silent"].map(String::from),
            ["--microphone-file".into(), file],
        ]
        .concat();
    } else {
        println!("\nSe abrirá tu micrófono y sonará la canción. Lo que cantes no se guarda.");
        println!("Mejor con audífonos: así el micrófono solo te oye a ti.");
        print!("Enter para empezar, Ctrl+C para salir. ");
        stdout().flush()?;
        stdin().read_line(&mut String::new())?;
    }
    let mut delay = options.delay.clone();
    if options.find_delay {
        delay = find_delay(&devices)?.or(delay);
    }
    let mut args = vec!["--song".into(), "try-song".into()];
    args.append(&mut devices);
    args.extend(
        options
            .voice
            .iter()
            .flat_map(|v| ["--voice".into(), v.clone()]),
    );
    args.extend(delay.iter().flat_map(|d| ["--delay".into(), d.clone()]));
    sing(folder, &args)
}

/// Leaves the song ready, unless it already is.
fn prepare(folder: &Path) -> Result<()> {
    if folder.join("song.json").exists() {
        return Ok(());
    }
    std::fs::create_dir_all(folder)?;
    println!("Preparando la canción...");
    let voice = song::pcm(&MARTINILLO.voice(0.0));
    let path = |name: &str| -> Result<String> {
        let path: PathBuf = folder.join(name);
        Ok(path
            .to_str()
            .ok_or("la carpeta tiene un nombre que no se puede usar")?
            .into())
    };
    let (from, music) = (path("microphone.pcm")?, path("music.pcm")?);
    std::fs::write(&from, voice)?;
    std::fs::write(&music, song::pcm(&MARTINILLO.music()))?;
    let args = [
        "--voice",
        &from,
        "--instrumental",
        &music,
        "--out",
        "try-song",
    ];
    let mut program = Program::start("prepare", &args)?;
    while program.next()?["type"] != "done" {}
    std::fs::remove_file(music)?;
    Ok(())
}

fn find_delay(devices: &[String]) -> Result<Option<String>> {
    println!("Van a sonar ocho tonos. Guarda silencio un momento.");
    let args: Vec<&str> = devices.iter().map(String::as_str).collect();
    let mut program = Program::start("delay", &args)?;
    loop {
        let line = match program.next() {
            Ok(line) => line,
            Err(error) => {
                println!("No se pudo medir el retraso: {error}");
                return Ok(None);
            }
        };
        if line["type"] == "delay" {
            println!("Tu voz llega {} ms tarde. Ya se corrige.", line["ms"]);
            return Ok(Some(line["ms"].to_string()));
        }
    }
}

fn sing(folder: &Path, args: &[String]) -> Result<()> {
    let sheet: Value = serde_json::from_slice(&std::fs::read(folder.join("song.json"))?)?;
    let pitch = sheet["melody"]["pitch"]
        .as_array()
        .ok_or("la canción no tiene melodía")?;
    let sure = sheet["melody"]["sure"]
        .as_array()
        .ok_or("la canción no tiene melodía")?;
    let melody: Vec<Moment> = pitch
        .iter()
        .zip(sure)
        .map(|(pitch, sure)| Moment {
            pitch: pitch.as_f64().map(|pitch| pitch as f32),
            sure: sure.as_f64().unwrap_or(0.0) as f32 / 100.0,
        })
        .collect();
    let words = MARTINILLO.words();
    let word = |word: &song::Timed| Word {
        start: word.start,
        end: word.end,
    };
    let phrases: Vec<Vec<Word>> = words.iter().map(|p| p.iter().map(word).collect()).collect();
    let levels = [Difficulty::Easy, Difficulty::Normal, Difficulty::Hard];
    let mut scores = levels.map(|level| Score::new(&phrases, melody.clone(), level, USUAL));

    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut program = Program::start("sing", &args)?;
    program.next()?;
    println!("\n  tiempo   nota | la tuya, y qué tan fuerte se oye\n");
    program.order(&json!({ "do": "play", "microphone": true }))?;
    let mut shown = 0;
    loop {
        let line = program.next()?;
        let ms = line["ms"].as_i64().unwrap_or(0);
        match line["type"].as_str() {
            Some("voice") => {
                let note = line["note"].as_f64().map(|note| note as f32);
                let level = line["level"].as_f64().unwrap_or(0.0) as f32;
                for score in &mut scores {
                    score.hear(Heard { ms, note, level });
                }
                let place = usize::try_from(ms / 10).unwrap_or(0);
                let wanted = melody.get(place).and_then(|moment| moment.pitch);
                let loud = "#".repeat((level * 20.0) as usize);
                let (wanted, note) = (name(wanted), name(note));
                print!(
                    "\r  {:5.1} s   {wanted:>4} | {note:<4} {loud:<20}",
                    ms as f64 / 1000.0
                );
                stdout().flush()?;
            }
            Some("position") => {
                // Each phrase is shown a little before it starts.
                let coming = words
                    .get(shown)
                    .filter(|phrase| phrase[0].start - 1000 <= ms);
                if let Some(phrase) = coming {
                    shown += 1;
                    let text: Vec<&str> = phrase.iter().map(|word| word.text).collect();
                    println!("\r  >> {:<60}", text.join(" "));
                }
                for (_, verdict) in scores[1].passed(ms) {
                    let verdict = match verdict {
                        Verdict::Perfect => "Perfecto",
                        Verdict::Good => "Bien",
                        Verdict::Almost => "Casi",
                        Verdict::Missed => "Se fue",
                    };
                    println!("\r     {verdict} · {} puntos{:40}", scores[1].points(), "");
                }
            }
            Some("paused") => return Err(format!("Se detuvo: {}", line["why"]).into()),
            Some("done") => break,
            _ => {}
        }
    }
    println!("\r{:60}\n", "");
    println!("De 10000 puntos, según la dificultad:");
    for (name, score) in ["Fácil", "Normal", "Difícil"].iter().zip(&scores) {
        println!("  {name:8} {:>5}", score.points());
    }
    Ok(())
}

/// The name of a note, as a person says it.
fn name(note: Option<f32>) -> String {
    const NAMES: [&str; 12] = [
        "do", "do#", "re", "re#", "mi", "fa", "fa#", "sol", "sol#", "la", "la#", "si",
    ];
    let place = note.map(|note| note.round().rem_euclid(12.0) as usize);
    let name = place.and_then(|place| NAMES.get(place));
    name.map_or_else(String::new, |name| (*name).into())
}

/// The program, as ymd runs it.
struct Program {
    child: Child,
    orders: ChildStdin,
    /// When it was last told that somebody is there.
    alive: Instant,
    said: Receiver<std::io::Result<String>>,
}

impl Program {
    fn start(word: &str, args: &[&str]) -> Result<Self> {
        let mut child = Command::new(std::env::current_exe()?)
            .args([word, "--protocol", "1"])
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let orders = child.stdin.take().ok_or("no input")?;
        let lines = BufReader::new(child.stdout.take().ok_or("no output")?).lines();
        let (sender, said) = mpsc::channel();
        std::thread::spawn(move || {
            for line in lines {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            orders,
            alive: Instant::now(),
            said,
        })
    }

    fn order(&mut self, order: &Value) -> Result<()> {
        Ok(writeln!(self.orders, "{order}")?)
    }

    /// The next line. While there is none, it says that somebody is there.
    fn next(&mut self) -> Result<Value> {
        loop {
            if self.alive.elapsed() > Duration::from_millis(500) {
                self.alive = Instant::now();
                // When it is done, it no longer listens.
                self.order(&json!({ "do": "alive" })).ok();
            }
            match self.said.recv_timeout(Duration::from_millis(100)) {
                Ok(line) => {
                    let line: Value = serde_json::from_str(&line?)?;
                    if line["type"] == "error" {
                        return Err(format!("{}: {}", line["kind"], line["detail"]).into());
                    }
                    return Ok(line);
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    return Err("el programa se cerró de golpe".into());
                }
            }
        }
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        // It is already gone if all went well.
        self.child.kill().ok();
        self.child.wait().ok();
    }
}
