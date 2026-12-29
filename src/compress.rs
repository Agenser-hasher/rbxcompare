//! Unpacks the two kinds of compressed chunk that Roblox writes.

use std::io::Read;

const ZSTD_MAGIC: [u8; 4] = [0x28, 0xb5, 0x2f, 0xfd];

pub fn decompress(data: &[u8], expected: usize) -> Result<Vec<u8>, String> {
    let out = if data.starts_with(&ZSTD_MAGIC) {
        let decoder =
            ruzstd::decoding::StreamingDecoder::new(data).map_err(|e| format!("zstd: {e}"))?;
        let mut out = Vec::new();
        // Never read more than the file promised, so a bad file cannot fill the memory.
        decoder
            .take(expected as u64 + 1)
            .read_to_end(&mut out)
            .map_err(|e| format!("zstd: {e}"))?;
        out
    } else {
        lz4(data, expected).ok_or("damaged lz4 data")?
    };
    if out.len() != expected {
        return Err(format!("expected {expected} bytes, got {}", out.len()));
    }
    Ok(out)
}

fn lz4(data: &[u8], expected: usize) -> Option<Vec<u8>> {
    let mut out: Vec<u8> = Vec::with_capacity(expected.min(data.len().saturating_mul(4)));
    let mut at = 0;

    // Lengths of 15 or more carry on in extra bytes until one is not 255.
    fn length(data: &[u8], at: &mut usize, start: usize) -> Option<usize> {
        let mut total = start;
        if start == 15 {
            loop {
                let byte = *data.get(*at)?;
                *at += 1;
                total += byte as usize;
                if byte != 255 {
                    break;
                }
            }
        }
        Some(total)
    }

    while at < data.len() {
        let token = data[at];
        at += 1;
        let literals = length(data, &mut at, (token >> 4) as usize)?;
        out.extend_from_slice(data.get(at..at.checked_add(literals)?)?);
        at += literals;
        if out.len() > expected {
            return None;
        }
        if at == data.len() {
            break; // the last sequence has no match
        }

        let offset = u16::from_le_bytes([data[at], *data.get(at + 1)?]) as usize;
        at += 2;
        let count = length(data, &mut at, (token & 15) as usize)? + 4;
        if offset == 0 || offset > out.len() || out.len() + count > expected {
            return None;
        }
        let from = out.len() - offset;
        if offset >= count {
            out.extend_from_within(from..from + count);
        } else {
            // The match overlaps what is being written, so copy byte by byte.
            for i in from..from + count {
                out.push(out[i]);
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lz4_literals_and_overlapping_match() {
        // "ab", then copy 6 bytes from 2 back, then the literal "!"
        let data = [0x22, b'a', b'b', 2, 0, 0x10, b'!'];
        assert_eq!(decompress(&data, 9).unwrap(), b"abababab!");
    }

    #[test]
    fn damaged_data_is_an_error() {
        assert!(decompress(&[0x22, b'a', b'b', 9, 0], 8).is_err()); // points before the start
        assert!(decompress(&[0xf0, 255], 8).is_err()); // length runs off the end
        assert!(decompress(&[0x10, b'a'], 5).is_err()); // too short
        assert!(decompress(&[0x28, 0xb5, 0x2f, 0xfd, 1, 2], 5).is_err());
    }
}
