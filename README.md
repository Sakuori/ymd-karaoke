<div align="center">

<h1>ymd-karaoke</h1>

<p><strong>Plays a karaoke song and listens to who sings it, on your own computer.</strong><br>Offline. Your voice is never stored: only a note and a level leave the program, unless you ask to share it.</p>

[![Release](https://img.shields.io/github/v/release/Sakuori/ymd-karaoke?display_name=tag&sort=semver)](https://github.com/Sakuori/ymd-karaoke/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
![Platforms: Windows and Linux](https://img.shields.io/badge/platforms-Windows%20%7C%20Linux-lightgrey)

[**Download**](https://github.com/Sakuori/ymd-karaoke/releases/latest) ·
[Try it](#try-it) ·
[Usage](#usage) ·
[Protocol](PROTOCOL.md) ·
[ymd](https://github.com/Sakuori/ymd)

</div>

`ymd-karaoke` is the program behind the Karaoke add-on of [ymd](https://github.com/Sakuori/ymd). It turns the separated voice and instrumental of a song into something to sing with, plays it, and says which note you sing about 30 times per second. It can also give your voice to ymd for your friends to hear it, and play theirs in its place of the song. The lyrics, the points and all that is seen belong to ymd.

## Highlights

- **Private by design.** The microphone is open only while the song plays. It closes with the pause, the end or the stop, and by itself within 3 seconds if ymd stops answering. No sound is ever written to disk.
- **Offline.** It has no network code, and CI sings a song on Linux with the network cut off.
- **Your voice is only shared if ymd asks for it** with `--share`, and stops at once when you say so. What leaves is a line of text for ymd, which is the one that takes it to others.
- **A voice from another computer falls on its place.** It follows a network that trembles and two clocks that don't count the same, and never lets a stranger make a loud noise.
- **In the key that suits you.** A song goes up to six semitones higher or lower while it plays, at the same speed and for the same points. Nothing is saved: each sample is moved just before it is heard.
- **It tells you from the speakers.** It knows what is playing, so the music that gets into the microphone is not taken for your voice.
- **It takes out the noise of the room.** A fan or a vacuum cleaner gives no points, and nobody else hears it. It is done here with arithmetic, without a network or a model to download.
- **One clock.** What sounds and what is heard are placed on the same line, and a test finds the delay of your devices.
- **It can be tested with no sound hardware.** An output that doesn't sound and a file in the place of the microphone behave as the real ones.
- **Rust without `unsafe`** in its own code.

## Try it

```sh
cargo run --release --example try
```

It prepares «Martinillo» (_Frère Jacques_), a song of the public domain made here with arithmetic, waits for you to press Enter, and then opens your default microphone and plays the song. You see each phrase, the note that is asked, the one you sing and how loud it is, and at the end your points in each difficulty. Headphones give the best result.

| Option            | What it does                                                         |
| ----------------- | -------------------------------------------------------------------- |
| `--voice 0.5`     | Plays the original voice too, from 0 to 1                            |
| `--delay`         | First finds out how late your voice comes. It needs the speakers     |
| `--devices`       | Only lists the microphones and outputs, for `--microphone`, `--output` |
| `--pretend`       | Nothing sounds and nobody is heard: a file sings                     |

## Usage

The input is what [ymd-separate](https://github.com/Sakuori/ymd-separate) leaves: two tracks of stereo, 16-bit, 44.1 kHz audio without a header.

```sh
mkdir song
ymd-karaoke prepare --protocol 1 --voice voice.pcm --instrumental instrumental.pcm --out song
ymd-karaoke sing --protocol 1 --song song
```

`prepare` leaves the two tracks compressed with Opus and a `song.json` with the melody, the beat and the volume. A song of 4 minutes takes about 6 MB. `sing` reads orders from its input and answers with one JSON object per line:

```text
> {"do":"play","microphone":true}
{"type":"playing","ms":0,"microphone":true}
{"type":"position","ms":100}
{"type":"voice","ms":131,"note":57.2,"level":0.63}
> {"do":"pause"}
{"type":"paused","ms":4210,"why":"asked"}
```

There are four more words for the sound: `hear` to play the song with the voice of who sings it in another computer, `listen` to try a microphone, `delay` to find out how late a voice comes, and `devices`. And four for what people draw: `template` leaves a sheet to paint a character on, and `character` checks a painted one and writes it again from its pixels. `stage-template` and `stage` do the same with the place where they sing. `art` leaves the stages and the characters that come with Karaoke. [PROTOCOL.md](PROTOCOL.md) (in Spanish) describes every argument, order, message and error.

## Download

Get the package for your system from the [latest release](https://github.com/Sakuori/ymd-karaoke/releases/latest) and check it against `SHA256SUMS`.

| System        | Package                                       | Sound  |
| ------------- | --------------------------------------------- | ------ |
| Windows (x64) | `ymd-karaoke-x86_64-pc-windows-msvc.zip`      | WASAPI |
| Linux (x64)   | `ymd-karaoke-x86_64-unknown-linux-gnu.tar.gz` | ALSA   |

## Building from source

You need stable Rust, and on Linux also the headers of ALSA (`libasound2-dev` on Debian and Ubuntu).

```sh
cargo test                  # with no microphone nor speakers
cargo build --release
```

| Library                                               | What for                                         | License           |
| ----------------------------------------------------- | ------------------------------------------------ | ----------------- |
| [cpal](https://github.com/RustAudio/cpal)             | The microphone and the output                    | Apache-2.0        |
| [ropus](https://github.com/0x4D44/ropus)           | Opus, in Rust                                    | BSD-3-Clause      |
| [ogg](https://github.com/RustAudio/ogg)               | The file that holds it                           | BSD-3-Clause      |
| [png](https://github.com/image-rs/image-png)          | What people draw                                 | MIT or Apache-2.0 |
| [rtrb](https://github.com/mgeier/rtrb)                | Hands the sound over without making a device wait | MIT or Apache-2.0 |
| [serde](https://serde.rs/), `serde_json`              | The messages                                     | MIT or Apache-2.0 |

The pitch, the beat, the resampler, the change of key, what follows a voice from afar and the points are in [`src`](src), with no more libraries.

## License

[MIT](LICENSE). Each package includes the licenses of the libraries it carries.
