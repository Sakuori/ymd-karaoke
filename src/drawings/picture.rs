//! Pictures as files. One that comes from anybody is looked at before it is opened, and only the
//! pixels of it go on: the new one is written from them.

use std::io::Cursor;

use png::{
    BitDepth, ColorType, Compression, Decoded, Decoder, DecodingError, Encoder, EncodingError,
    Filter, Limits, StreamingDecoder, Transformations, UnfilterRegion,
};

use crate::drawings::Canvas;
use crate::drawings::palette::Reduced;
use crate::drawings::pixels::Picture;
use crate::events::{Fault, Kind, Told};

const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
/// Bytes that the library can take for itself. It needs a line of the sheet, and little more.
const LIMITS: Limits = Limits { bytes: 1024 * 1024 };

/// A part of a PNG.
struct Chunk<'a> {
    name: [u8; 4],
    body: &'a [u8],
    /// With its size, its name and its sum.
    whole: &'a [u8],
}

fn next<'a>(rest: &mut &'a [u8]) -> Option<Chunk<'a>> {
    let ([a, b, c, d, name @ ..], _) = rest.split_first_chunk::<8>()?;
    let long = usize::try_from(u32::from_be_bytes([*a, *b, *c, *d])).ok()?;
    let (whole, after) = rest.split_at_checked(long.checked_add(12)?)?;
    let body = whole.get(8..8 + long)?;
    *rest = after;
    let name = *name;
    Some(Chunk { name, body, whole })
}

/// A sheet that can be opened.
struct Checked {
    /// The file with only what makes the picture, so that the library sees nothing else of it.
    png: Vec<u8>,
    /// Bytes of the picture once they are not compressed.
    long: usize,
}

/// Looks at a file without opening the picture.
fn check(canvas: &Canvas, file: &[u8]) -> Result<Checked, Told> {
    let format = |detail| canvas.wrong(Fault::Format, detail);
    let signed = file.strip_prefix(SIGNATURE);
    let mut rest = signed.ok_or_else(|| format("it is not a PNG"))?;
    let first = next(&mut rest).filter(|chunk| &chunk.name == b"IHDR");
    let first = first.ok_or_else(|| format("it has no header"))?;
    let Ok([sides @ .., depth, color, _, _, interlaced]) = <[u8; 13]>::try_from(first.body) else {
        return Err(format("its header is not one"));
    };
    let [wide, high] =
        [canvas.w, canvas.h].map(|side| u32::try_from(side).unwrap_or(0).to_be_bytes());
    if sides != *[wide, high].as_flattened() {
        let why = format!("it is not {}×{}", canvas.w, canvas.h);
        return Err(canvas.wrong(Fault::Size, why));
    }
    if depth != 8 {
        return Err(format("it does not have 8 bits for each color"));
    }
    let (values, mut clear) = match color {
        0 | 3 => (1, false),
        2 => (3, false),
        4 => (2, true),
        6 => (4, true),
        _ => return Err(format("its kind of color is not known")),
    };
    let mut png = [SIGNATURE, first.whole].concat();
    let mut last = 0;
    while last != 4 {
        let chunk = next(&mut rest).ok_or_else(|| format("it is cut"))?;
        let place = match &chunk.name {
            b"PLTE" => 1,
            b"tRNS" => 2,
            b"IDAT" => 3,
            b"IEND" => 4,
            b"acTL" | b"fcTL" | b"fdAT" => return Err(format("it is animated")),
            // What begins with a small letter is not needed to see the picture.
            [first, ..] if first.is_ascii_lowercase() => continue,
            _ => return Err(format("it has a part that is not known")),
        };
        if place < last || (place == last && place != 3) {
            return Err(format("its parts are not in order"));
        }
        clear |= place == 2;
        last = place;
        png.extend_from_slice(chunk.whole);
    }
    if !rest.is_empty() {
        return Err(format("there is something after the picture"));
    }
    if !clear {
        return Err(format("nothing of it can be clear"));
    }
    let long = if interlaced == 0 {
        lines(canvas.w, canvas.h, values)
    } else {
        // Of each 8×8 pixels, those that are in each one of its seven pictures.
        let parts = [(1, 1), (1, 1), (2, 1), (2, 2), (4, 2), (4, 4), (8, 4)];
        let parts = parts.map(|(w, h)| lines(canvas.w / 8 * w, canvas.h / 8 * h, values));
        parts.into_iter().sum()
    };
    Ok(Checked { png, long })
}

/// Each line of a picture has one byte more.
fn lines(w: usize, h: usize, values: usize) -> usize {
    (w * values + 1) * h
}

/// Whether what is compressed is as long as the picture says. It stops at the first byte that is
/// too much: a file of 4 MB can have 4 GB inside.
fn is_whole(sheet: &Checked) -> Result<bool, DecodingError> {
    let Checked { png, long } = sheet;
    let mut decoder = StreamingDecoder::new();
    let mut region = UnfilterRegion::default();
    let mut lines = vec![0; long + 1];
    let mut rest = png.as_slice();
    while region.filled <= *long && !rest.is_empty() {
        let (used, what) = decoder.update(rest, Some(&mut region.as_buf(&mut lines)))?;
        if matches!(what, Decoded::ImageDataFlushed) {
            break;
        }
        rest = rest.get(used..).unwrap_or_default();
    }
    Ok(region.filled == *long)
}

/// Opens the sheet of somebody.
pub fn read(canvas: &Canvas, file: Vec<u8>) -> Result<Picture, Told> {
    let format = |detail: &str| canvas.wrong(Fault::Format, detail);
    // What the library says never has a path nor a text of the file.
    let unread = |error: DecodingError| format(&error.to_string());
    let sheet = check(canvas, &file)?;
    drop(file);
    if !is_whole(&sheet).map_err(unread)? {
        return Err(format("the picture is not as long as it says"));
    }
    let mut decoder = Decoder::new_with_limits(Cursor::new(sheet.png), LIMITS);
    decoder.set_transformations(Transformations::ALPHA);
    let mut reader = decoder.read_info().map_err(unread)?;
    let mut bytes = vec![0; reader.output_buffer_size().unwrap_or(0)];
    let read = reader.next_frame(&mut bytes).map_err(unread)?;
    let picture = match read.color_type {
        ColorType::Rgba => {
            let pixels = bytes.as_chunks().0.iter().copied();
            Picture::new(canvas.w, canvas.h, pixels)
        }
        ColorType::GrayscaleAlpha => {
            let pixels = bytes.as_chunks().0.iter();
            let pixels = pixels.map(|[gray, opaque]| [*gray, *gray, *gray, *opaque]);
            Picture::new(canvas.w, canvas.h, pixels)
        }
        _ => return Err(format("its colors are of another kind")),
    };
    Ok(picture)
}

/// A new file with a picture: its header, its pixels and its end.
pub fn write(picture: &Picture) -> Result<Vec<u8>, Told> {
    let pixels = picture.pixels.as_flattened();
    encode(picture.w, picture.h, pixels, |encoder| {
        encoder.set_color(ColorType::Rgba);
        encoder.set_filter(Filter::Adaptive);
    })
}

/// The same, with few colors.
pub fn write_reduced(w: usize, h: usize, reduced: &Reduced) -> Result<Vec<u8>, Told> {
    let colors = reduced.palette.iter().flat_map(|[r, g, b, _]| [*r, *g, *b]);
    let colors: Vec<u8> = colors.collect();
    // Those that are not said are opaque, and they go last.
    let clear = reduced.palette.iter().map(|pixel| pixel[3]);
    let clear: Vec<u8> = clear.take_while(|opaque| *opaque < u8::MAX).collect();
    encode(w, h, &reduced.places, |encoder| {
        encoder.set_color(ColorType::Indexed);
        encoder.set_palette(colors);
        encoder.set_trns(clear);
        encoder.set_filter(Filter::NoFilter);
    })
}

fn encode<'a>(
    w: usize,
    h: usize,
    body: &[u8],
    set: impl FnOnce(&mut Encoder<'a, &mut Vec<u8>>),
) -> Result<Vec<u8>, Told> {
    let unwritten = |error: EncodingError| Told::new(Kind::Internal, error.to_string());
    let side = |side: usize| u32::try_from(side).unwrap_or(0);
    let mut file = Vec::new();
    let mut encoder = Encoder::new(&mut file, side(w), side(h));
    encoder.set_depth(BitDepth::Eight);
    // More than this takes four times longer with some pictures, and saves less than a 1 %.
    encoder.set_compression(Compression::Balanced);
    set(&mut encoder);
    let mut writer = encoder.write_header().map_err(unwritten)?;
    writer.write_image_data(body).map_err(unwritten)?;
    writer.finish().map_err(unwritten)?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawings::pixels::Pixel;

    const WIDTH: usize = 2048;
    const HEIGHT: usize = 1280;
    const CANVAS: Canvas = Canvas {
        kind: Kind::Character,
        w: WIDTH,
        h: HEIGHT,
        heaviest: 0,
    };

    const HEADER: [u8; 5] = [8, 6, 0, 0, 0];

    /// A chunk with its sum.
    fn chunk(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut sum = u32::MAX;
        for byte in name.iter().chain(body) {
            sum ^= u32::from(*byte);
            for _ in 0..8 {
                sum = (sum >> 1) ^ if sum & 1 == 1 { 0xedb8_8320 } else { 0 };
            }
        }
        let long = u32::try_from(body.len()).unwrap().to_be_bytes();
        [&long, name.as_slice(), body, &(!sum).to_be_bytes()].concat()
    }

    fn header(w: u32, h: u32, rest: [u8; 5]) -> Vec<u8> {
        chunk(
            b"IHDR",
            &[&w.to_be_bytes(), &h.to_be_bytes(), &rest[..]].concat(),
        )
    }

    /// The bytes of a picture as a PNG has them, but with nothing compressed.
    fn stored(lines: &[u8]) -> Vec<u8> {
        let mut data = vec![0x78, 1];
        let mut parts = lines.chunks(0xffff).peekable();
        while let Some(part) = parts.next() {
            let long = u16::try_from(part.len()).unwrap();
            data.push(u8::from(parts.peek().is_none()));
            data.extend(long.to_le_bytes());
            data.extend((!long).to_le_bytes());
            data.extend(part);
        }
        // Nobody looks at its sum: each chunk has its own.
        data.extend([0; 4]);
        data
    }

    fn file(chunks: &[Vec<u8>]) -> Vec<u8> {
        [SIGNATURE, &chunks.concat()].concat()
    }

    /// A stripe of colors, and nothing around it.
    fn dot(x: usize, y: usize) -> bool {
        (100..200).contains(&x) && (30..70).contains(&y)
    }

    fn lines_of<const N: usize>(value: impl Fn(usize, usize) -> [u8; N]) -> Vec<u8> {
        let mut lines = Vec::new();
        for y in 0..HEIGHT {
            lines.push(0);
            lines.extend((0..WIDTH).flat_map(|x| value(x, y)));
        }
        lines
    }

    fn expected(value: impl Fn(usize, usize) -> Pixel) -> Picture {
        let pixels = (0..HEIGHT).flat_map(|y| (0..WIDTH).map(move |x| (x, y)));
        Picture::new(WIDTH, HEIGHT, pixels.map(|(x, y)| value(x, y)))
    }

    fn empty() -> Vec<u8> {
        write(&Picture::blank(WIDTH, HEIGHT)).unwrap()
    }

    /// The parts of a file that this program wrote.
    fn parts(file: &[u8]) -> Vec<([u8; 4], Vec<u8>)> {
        let mut rest = file.strip_prefix(SIGNATURE).unwrap();
        let chunks = std::iter::from_fn(|| next(&mut rest));
        chunks.map(|part| (part.name, part.body.to_vec())).collect()
    }

    #[test]
    fn opens_what_people_save() {
        let shade = |x: usize| u8::try_from(x).unwrap();
        let color = |x, y| {
            if dot(x, y) {
                [shade(x), 20, 30, 255]
            } else {
                [0; 4]
            }
        };
        let gray = |x, y| if dot(x, y) { [shade(x), 200] } else { [9, 0] };
        let whole = expected(color);
        let of_gray = expected(|x, y| {
            let [shade, opaque] = gray(x, y);
            [shade, shade, shade, opaque]
        });
        let opaque_gray = expected(|x, y| match dot(x, y) {
            true => [shade(x), shade(x), shade(x), 255],
            false => [0; 4],
        });
        let save = |kind: u8, before: &[Vec<u8>], lines: &[u8]| {
            let first = header(2048, 1280, [8, kind, 0, 0, 0]);
            let last = [chunk(b"IDAT", &stored(lines)), chunk(b"IEND", b"")];
            read(&CANVAS, file(&[&[first], before, &last].concat())).unwrap()
        };
        assert!(save(6, &[], &lines_of(color)) == whole);
        assert!(save(4, &[], &lines_of(gray)) == of_gray);
        // With one color that is clear.
        let clear = chunk(b"tRNS", &[0, 1, 0, 2, 0, 3]);
        let lines = lines_of(|x, y| {
            if dot(x, y) {
                [shade(x), 20, 30]
            } else {
                [1, 2, 3]
            }
        });
        assert!(save(2, &[clear], &lines) == whole);
        let lines = lines_of(|x, y| if dot(x, y) { [shade(x)] } else { [7] });
        assert!(save(0, &[chunk(b"tRNS", &[0, 7])], &lines) == opaque_gray);
        let palette = (0..=255).flat_map(|i| [i, 20, 30]).collect::<Vec<u8>>();
        let palette = [chunk(b"PLTE", &palette), chunk(b"tRNS", &[0])];
        let lines = lines_of(|x, y| if dot(x, y) { [shade(x)] } else { [0] });
        assert!(save(3, &palette, &lines) == whole);
        // In seven pictures, from the one with the fewest pixels to the whole one.
        let mut lines = Vec::new();
        for (x, y, across, down) in [
            (0, 0, 8, 8),
            (4, 0, 8, 8),
            (0, 4, 4, 8),
            (2, 0, 4, 4),
            (0, 2, 2, 4),
            (1, 0, 2, 2),
            (0, 1, 1, 2),
        ] {
            for y in (y..HEIGHT).step_by(down) {
                lines.push(0);
                lines.extend((x..WIDTH).step_by(across).flat_map(|x| color(x, y)));
            }
        }
        let first = header(2048, 1280, [8, 6, 0, 0, 1]);
        let last = [chunk(b"IDAT", &stored(&lines)), chunk(b"IEND", b"")];
        let interlaced = read(&CANVAS, file(&[&[first], &last[..]].concat())).unwrap();
        assert!(interlaced == whole);
    }

    #[test]
    fn refuses_what_is_not_a_sheet() {
        let good = empty();
        let first = header(2048, 1280, HEADER);
        let at = SIGNATURE.len() + first.len();
        assert_eq!(good[..at], file(std::slice::from_ref(&first)));
        let (body, end) = (&good[at..good.len() - 12], chunk(b"IEND", b""));
        let around = |before: &[u8], after: &[u8]| {
            [&good[..at], before, body, after, end.as_slice()].concat()
        };
        assert!(read(&CANVAS, around(b"", b"")).is_ok());
        let with = |rest: [u8; 5]| [&file(&[header(2048, 1280, rest)]), &good[at..]].concat();
        let sized = |w, h| [&file(&[header(w, h, HEADER)]), &good[at..]].concat();
        let lines = lines_of(|_, _| [0; 4]);
        let long = |lines: &[u8]| {
            let picture = chunk(b"IDAT", &stored(lines));
            read(&CANVAS, file(&[first.clone(), picture, end.clone()]))
        };
        assert!(long(&lines).is_ok());
        let mut damaged = good.clone();
        damaged[at + 20] ^= 1;
        for (what, file, why) in [
            ("nothing", Vec::new(), Fault::Format),
            ("a JPEG", b"\xff\xd8\xff\xe0".repeat(9), Fault::Format),
            ("only the start", good[..at].to_vec(), Fault::Format),
            ("cut", good[..good.len() - 20].to_vec(), Fault::Format),
            ("no end", good[..good.len() - 12].to_vec(), Fault::Format),
            ("damaged", damaged, Fault::Format),
            ("no header", file(std::slice::from_ref(&end)), Fault::Format),
            ("two headers", around(&first, b""), Fault::Format),
            ("narrow", sized(2047, 1280), Fault::Size),
            ("turned", sized(1280, 2048), Fault::Size),
            ("no size", sized(0, 0), Fault::Size),
            ("huge", sized(60_000, 60_000), Fault::Size),
            ("16 bits", with([16, 6, 0, 0, 0]), Fault::Format),
            ("4 bits", with([4, 3, 0, 0, 0]), Fault::Format),
            ("another color", with([8, 5, 0, 0, 0]), Fault::Format),
            ("another filter", with([8, 6, 0, 1, 0]), Fault::Format),
            ("nothing clear", with([8, 2, 0, 0, 0]), Fault::Format),
            ("no palette", with([8, 3, 0, 0, 0]), Fault::Format),
            (
                "animated",
                around(&chunk(b"acTL", &[0, 0, 0, 2, 0, 0, 0, 0]), b""),
                Fault::Format,
            ),
            (
                "frames",
                around(b"", &chunk(b"fdAT", &[0; 9])),
                Fault::Format,
            ),
            ("unknown", around(&chunk(b"ABCD", b""), b""), Fault::Format),
            ("late", around(b"", &chunk(b"tRNS", b"")), Fault::Format),
            ("after", [&good, &b"PK"[..]].concat(), Fault::Format),
            ("two", [&good, &good[..]].concat(), Fault::Format),
        ] {
            let told = read(&CANVAS, file).unwrap_err();
            assert_eq!(told.flaw.map(|flaw| flaw.why), Some(why), "{what}");
        }
        // The three kinds that can have nothing clear when they do not say what is.
        let palette = chunk(b"PLTE", &[1; 9]);
        for (kind, before, values) in [(0, &b""[..], 1), (2, b"", 3), (3, &palette, 1)] {
            let lines = vec![0; (WIDTH * values + 1) * HEIGHT];
            let first = file(&[header(2048, 1280, [8, kind, 0, 0, 0])]);
            let picture = chunk(b"IDAT", &stored(&lines));
            let told = read(&CANVAS, [&first, before, &picture, &end].concat()).unwrap_err();
            assert_eq!(told.detail, "nothing of it can be clear");
        }
        let line = 1 + WIDTH * 4;
        for wrong in [
            &lines[..lines.len() - 1],
            &lines[..line * 5],
            &[&lines[..], &[0]].concat(),
            &lines.repeat(3),
        ] {
            let told = long(wrong).unwrap_err();
            assert_eq!(told.flaw.map(|flaw| flaw.why), Some(Fault::Format));
        }
    }

    #[test]
    fn writes_the_pixels_and_nothing_else() {
        let picture = expected(|x, y| match dot(x, y) {
            true => [u8::try_from(x).unwrap(), 20, 30, 128],
            false => [0; 4],
        });
        let file = write(&picture).unwrap();
        let names: Vec<_> = parts(&file).into_iter().map(|(name, _)| name).collect();
        assert_eq!(names, [*b"IHDR", *b"IDAT", *b"IEND"]);
        assert!(read(&CANVAS, file).unwrap() == picture);
    }

    #[test]
    fn few_colors_are_written_too() {
        let palette = vec![[0; 4], [1, 2, 3, 100], [4, 5, 6, 255], [7, 8, 9, 255]];
        let picture = expected(|x, y| if dot(x, y) { palette[x % 4] } else { [0; 4] });
        let places = (0..WIDTH * HEIGHT).map(|i| (i % WIDTH, i / WIDTH));
        let places = places.map(|(x, y)| if dot(x, y) { x % 4 } else { 0 });
        let places = places.map(|place| u8::try_from(place).unwrap()).collect();
        let file = write_reduced(WIDTH, HEIGHT, &Reduced { palette, places }).unwrap();
        let parts = parts(&file);
        let names: Vec<_> = parts.iter().map(|(name, _)| *name).collect();
        assert_eq!(names, [*b"IHDR", *b"PLTE", *b"tRNS", *b"IDAT", *b"IEND"]);
        // What is not said is opaque.
        assert_eq!(parts[2].1, [0, 100]);
        assert!(read(&CANVAS, file).unwrap() == picture);
    }
}
