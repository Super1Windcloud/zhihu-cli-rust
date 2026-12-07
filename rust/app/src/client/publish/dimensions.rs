use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::LazyLock;

use imagesize::{Compression, ImageType};
use regex::bytes::Regex;

pub(super) fn read(path: &Path) -> Option<(u32, u32)> {
    let file = BufReader::new(File::open(path).ok()?);
    let (width, height) = image::ImageReader::new(file)
        .with_guessed_format()
        .ok()
        .and_then(|reader| reader.into_dimensions().ok())
        .or_else(|| supplemental_dimensions(path))?;
    // Pillow rejects images above twice its default MAX_IMAGE_PIXELS.
    (width != 0 && height != 0 && u64::from(width) * u64::from(height) <= 178_956_970)
        .then_some((width, height))
}

fn supplemental_dimensions(path: &Path) -> Option<(u32, u32)> {
    let file = File::open(path).ok()?;
    let length = file.metadata().ok()?.len();
    let mut reader = BufReader::new(file);
    let mut header = Vec::new();
    (&mut reader).take(512).read_to_end(&mut header).ok()?;

    match header.as_slice() {
        [0xff, 0x4f, 0xff, 0x51, ..] => {
            let (width, height) = (be_u32(&header, 8)?, be_u32(&header, 12)?);
            let (x_offset, y_offset) = (be_u32(&header, 16)?, be_u32(&header, 20)?);
            let components = be_u16(&header, 40)?;
            let segment_length = u64::from(be_u16(&header, 4)?);
            ((38..=length.checked_sub(4)?).contains(&segment_length)
                && (1..=4).contains(&components))
            .then_some(())?;
            Some((width.checked_sub(x_offset)?, height.checked_sub(y_offset)?))
        }
        [0, 0, 0, 12, b'j', b'P', b' ', b' ', 13, 10, 135, 10, ..] => {
            reader.seek(SeekFrom::Start(12)).ok()?;
            let jp2_header = find_box(&mut reader, length.checked_sub(12)?, b"jp2h")?;
            let image_header = find_box(&mut reader, jp2_header, b"ihdr")?;
            (image_header >= 14).then_some(())?;
            let mut data = [0; 8];
            reader.read_exact(&mut data).ok()?;
            Some((be_u32(&data, 4)?, be_u32(&data, 0)?))
        }
        [10, version @ (0 | 2 | 3 | 5), _, bits, ..] => {
            let planes = *header.get(65)?;
            let supported = matches!((version, bits, planes), (_, 1, 1 | 2 | 4) | (5, 8, 1 | 3));
            (header.len() >= 68 && supported && (bits != &8 || planes != 1 || length >= 769))
                .then_some(())?;
            let coordinate = |offset| {
                let bytes = header.get(offset..offset + 2)?.try_into().ok()?;
                Some(u32::from(u16::from_le_bytes(bytes)))
            };
            Some((
                (coordinate(8)? + 1).checked_sub(coordinate(4)?)?,
                (coordinate(10)? + 1).checked_sub(coordinate(6)?)?,
            ))
        }
        [1, 218, _, 1 | 2, ..] => {
            let shape = (be_u16(&header, 4)?, be_u16(&header, 10)?);
            matches!(shape, (1 | 2, 1) | (3, 3 | 4)).then_some(())?;
            Some((be_u16(&header, 6)?.into(), be_u16(&header, 8)?.into()))
        }
        _ => xbm_dimensions(&header).or_else(|| {
            reader.rewind().ok()?;
            let format = imagesize::reader_type(&mut reader).ok()?;
            if !matches!(
                format,
                ImageType::Heif(Compression::Av1)
                    | ImageType::Dds(_)
                    | ImageType::Psd
                    | ImageType::Qoi
                    | ImageType::Tga
            ) {
                return None;
            }
            reader.rewind().ok()?;
            let size = imagesize::reader_size(&mut reader).ok()?;
            Some((size.width.try_into().ok()?, size.height.try_into().ok()?))
        }),
    }
}

fn find_box(reader: &mut BufReader<File>, mut remaining: u64, target: &[u8; 4]) -> Option<u64> {
    while remaining >= 8 {
        let mut header = [0; 8];
        reader.read_exact(&mut header).ok()?;
        let (size, header_size) = match be_u32(&header, 0)? {
            0 => (remaining, 8),
            1 if remaining >= 16 => {
                let mut size = [0; 8];
                reader.read_exact(&mut size).ok()?;
                (u64::from_be_bytes(size), 16)
            }
            size => (u64::from(size), 8),
        };
        let payload = size.checked_sub(header_size)?;
        remaining = remaining.checked_sub(size)?;
        if &header[4..] == target {
            return Some(payload);
        }
        reader
            .seek(SeekFrom::Current(payload.try_into().ok()?))
            .ok()?;
    }
    None
}

fn be_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_be_bytes(
        bytes.get(offset..offset + 2)?.try_into().ok()?,
    ))
}

fn be_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        bytes.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

fn xbm_dimensions(header: &[u8]) -> Option<(u32, u32)> {
    static HEADER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?s-u)^[ \t\r\n]*#define[ \t]+[^\r\n]*_width[ \t]+([0-9]+)[\r\n]+",
            r"#define[ \t]+[^\r\n]*_height[ \t]+([0-9]+)[\r\n]+.*_bits\[\]",
        ))
        .expect("valid XBM header pattern")
    });
    let captures = HEADER.captures(header)?;
    let number = |index| {
        std::str::from_utf8(captures.get(index)?.as_bytes())
            .ok()?
            .parse()
            .ok()
    };
    Some((number(1)?, number(2)?))
}
