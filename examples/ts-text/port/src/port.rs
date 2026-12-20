//! The port of `src/text.ts`: `shout` and `initials`.
//!
//! JavaScript habits kept on purpose: `initials` takes the first UTF-16 unit of each word, which is
//! half of a pair when the word starts with a character beyond U+FFFF, so its text crosses as units.

/// Port of `shout` (`src/text.ts:1`).
///
/// Return `Err` where the original throws, with the error's class before a colon.
pub fn shout(text: &str) -> Result<String, String> {
    let mut out: String = text.to_uppercase();
    out.push('!');
    Ok(out)
}

/// What `\s` matches in a JavaScript regular expression.
fn is_space(unit: u16) -> bool {
    (unit >= 9 && unit <= 13)
        || unit == 0x20
        || unit == 0xa0
        || unit == 0x1680
        || (unit >= 0x2000 && unit <= 0x200a)
        || unit == 0x2028
        || unit == 0x2029
        || unit == 0x202f
        || unit == 0x205f
        || unit == 0x3000
        || unit == 0xfeff
}

/// Appends a character in upper case, as UTF-16 units.
fn push_upper(out: &mut Vec<u16>, character: char) {
    for upper in character.to_uppercase() {
        let mut buffer: [u16; 2] = [0, 0];
        for &unit in upper.encode_utf16(&mut buffer).iter() {
            out.push(unit);
        }
    }
}

/// JavaScript's `toUpperCase`: a pair is one character, and half of a pair alone stays as it is.
fn upper(units: &[u16]) -> Vec<u16> {
    let mut out: Vec<u16> = Vec::new();
    let mut at: usize = 0;
    while at < units.len() {
        let unit = units[at];
        let is_high = unit >= 0xd800 && unit <= 0xdbff;
        let is_low = unit >= 0xdc00 && unit <= 0xdfff;
        if is_high && at + 1 < units.len() && units[at + 1] >= 0xdc00 && units[at + 1] <= 0xdfff {
            let code: u32 = 0x10000 + (((unit as u32) - 0xd800) << 10) + ((units[at + 1] as u32) - 0xdc00);
            match char::from_u32(code) {
                Some(character) => push_upper(&mut out, character),
                None => {
                    out.push(unit);
                    out.push(units[at + 1]);
                }
            }
            at += 2;
            continue;
        }
        if is_high || is_low {
            out.push(unit);
        } else {
            match char::from_u32(unit as u32) {
                Some(character) => push_upper(&mut out, character),
                None => out.push(unit),
            }
        }
        at += 1;
    }
    out
}

/// Port of `initials` (`src/text.ts:5`).
///
/// Return `Err` where the original throws, with the error's class before a colon.
pub fn initials(name: &[u16]) -> Result<Vec<u16>, String> {
    let mut firsts: Vec<u16> = Vec::new();
    let mut in_word = false;
    for &unit in name {
        if is_space(unit) {
            in_word = false;
        } else if !in_word {
            in_word = true;
            firsts.push(unit);
        }
    }
    Ok(upper(firsts.as_slice()))
}
