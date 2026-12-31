//! SNIA LTFS 2.5.1 §7 scalar encodings.
use super::{FIELD_LIMIT, INVALID, LIMIT, MAX_PATH, Result};
use unicode_normalization::is_nfc;

fn xml_character(c: char) -> bool {
    matches!(c, '\t' | '\r' | '\n' | '\u{20}'..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..)
}

pub(super) fn check_string(s: &str) -> Result<()> {
    if !is_nfc(s) || !s.chars().all(xml_character) {
        return Err("Expected NFC Unicode text valid in XML 1.0.".into());
    }
    Ok(())
}

pub(super) fn timestamp(s: &str) -> Result<()> {
    let bad = "Invalid LTFS UTC nanosecond timestamp.";
    let format = b"0000-00-00T00:00:00.000000000Z";
    if s.len() != format.len()
        || !s.bytes().zip(format).all(|(c, &pattern)| {
            if pattern == b'0' {
                c.is_ascii_digit()
            } else {
                c == pattern
            }
        })
    {
        return Err(bad.into());
    }
    let digits = |part: &str| part.parse::<u32>().unwrap();
    let year = digits(&s[..4]);
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days = match digits(&s[5..7]) {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return Err(bad.into()),
    };
    if year == 0
        || !(1..=days).contains(&digits(&s[8..10]))
        || digits(&s[11..13]) > 23
        || digits(&s[14..16]) > 59
        || digits(&s[17..19]) > 59
    {
        return Err(bad.into());
    }
    Ok(())
}

#[derive(Clone, Copy)]
pub(super) enum Name {
    Volume,
    Component,
    Pattern,
    Key,
    Target,
}

// Annex G.1 allows C0 controls other than NUL as percent triplets. They
// must never enter literal XML, ordinary strings or host path operations.
pub(super) fn encoded_control(c: char) -> bool {
    matches!(c, '\u{1}'..='\u{8}' | '\u{b}' | '\u{c}' | '\u{e}'..='\u{1f}')
}

pub(super) fn check_name(value: &str, kind: Name) -> Result<()> {
    if !is_nfc(value)
        || !value
            .chars()
            .all(|c| xml_character(c) || encoded_control(c))
    {
        return Err("Invalid LTFS name character or normalization.".into());
    }
    if matches!(kind, Name::Target) {
        return if !value.is_empty() && value.len() <= MAX_PATH {
            Ok(())
        } else {
            Err(INVALID.into())
        };
    }
    if (value.is_empty() && !matches!(kind, Name::Volume))
        || value.chars().count() > 255
        || (value.contains('/') && !matches!(kind, Name::Key))
        || (matches!(kind, Name::Component)
            && (matches!(value, "." | "..")
                || value.starts_with('\\')
                || value.contains(":\\")
                || value.split('\\').any(|p| p == "..")))
    {
        return Err("Invalid LTFS name or unsafe path component.".into());
    }
    Ok(())
}

// Symlinks are inert index metadata. A leading '/' refers to the LTFS root,
// never the host. Do not accept a relative target that escapes the volume.
pub(super) fn check_target(target: &str, path: &str) -> Result<()> {
    check_name(target, Name::Target)?;
    let mut depth = if target.starts_with('/') {
        0
    } else {
        path.matches('/').count()
    };
    if target.contains('\\') || target.starts_with("//") {
        return Err("Invalid LTFS symbolic link path.".into());
    }
    for part in target.split('/') {
        match part {
            "" | "." => (),
            ".." => {
                depth = depth
                    .checked_sub(1)
                    .ok_or("LTFS symbolic link leaves the volume.")?
            }
            _ => {
                check_name(part, Name::Component)?;
                depth += 1;
            }
        }
    }
    Ok(())
}

pub(super) fn decode_name(raw: String, encoded: bool, kind: Name) -> Result<String> {
    let bad = "Invalid LTFS name encoding.";
    if raw.contains(':')
        || (raw.contains('/') && !matches!(kind, Name::Target))
        || raw.len() > MAX_PATH * 3
    {
        return Err(bad.into());
    }
    let value = if encoded {
        let mut bytes = raw.bytes();
        let mut out = Vec::with_capacity(raw.len());
        while let Some(b) = bytes.next() {
            if b == b'%' {
                let mut digit = || (bytes.next()? as char).to_digit(16).map(|d| d as u8);
                let octet = (digit().ok_or(bad)? << 4) | digit().ok_or(bad)?;
                // A percent-escaped slash must never introduce a new path component.
                if octet == b'/' && !matches!(kind, Name::Key) {
                    return Err(bad.into());
                }
                out.push(octet);
            } else {
                out.push(b);
            }
        }
        String::from_utf8(out).map_err(|_| bad)?
    } else {
        raw
    };
    check_name(&value, kind)?;
    Ok(value)
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub(super) fn base64(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let a = chunk[0];
        let b = chunk.get(1).copied().unwrap_or_default();
        let c = chunk.get(2).copied().unwrap_or_default();
        s.push(B64[(a >> 2) as usize] as char);
        s.push(B64[((a & 3) << 4 | b >> 4) as usize] as char);
        s.push(if chunk.len() > 1 {
            B64[((b & 15) << 2 | c >> 6) as usize] as char
        } else {
            '='
        });
        s.push(if chunk.len() > 2 {
            B64[(c & 63) as usize] as char
        } else {
            '='
        });
    }
    s
}

pub(super) fn binary(value: &str) -> Result<Vec<u8>> {
    let bad = "Invalid LTFS base64 value.";
    let mut data = Vec::new();
    let (mut word, mut bits, mut padding) = (0u16, 0u32, 0u32);
    for c in value.bytes() {
        let digit = match c {
            b' ' | b'\r' | b'\t' | b'\n' => continue,
            b'=' if padding < 2 => {
                padding += 1;
                continue;
            }
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return Err(bad.into()),
        };
        if padding != 0 {
            return Err(bad.into());
        }
        word = word << 6 | u16::from(digit);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            data.push((word >> bits) as u8);
            word &= (1 << bits) - 1;
            if data.len() > FIELD_LIMIT {
                return Err(LIMIT.into());
            }
        }
    }
    if bits != 2 * padding || word != 0 {
        return Err(bad.into());
    }
    Ok(data)
}
