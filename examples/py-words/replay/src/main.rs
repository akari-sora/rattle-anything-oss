// Written by rattle-anything from rattle-anything.json. Don't edit it: `init` and `refresh` write it again.
//
// It reads one case per line on standard input, calls the port, and prints one answer per line.
//   in:   INDEX <tab> FUNCTION <tab> ARGUMENT ..
//   out:  INDEX <tab> ok <tab> VALUE
//         INDEX <tab> err <tab> THE MESSAGE'S BYTES IN HEX
//         INDEX <tab> bad                (this program could not read the case)
// Numbers are decimal, floats are their bits in hex, text and bytes are hex, and an optional
// value is `~` for none or `=` before the value. The answers are compared outside this program.

use words_port::port;

fn digit(byte: u8) -> Option<u8> {
    if byte >= b'0' && byte <= b'9' {
        Some(byte - b'0')
    } else if byte >= b'a' && byte <= b'f' {
        Some(byte - b'a' + 10)
    } else {
        None
    }
}

#[allow(dead_code)]
fn bytes_of(field: &str) -> Option<Vec<u8>> {
    let raw = field.as_bytes();
    if raw.len() % 2 != 0 {
        return None;
    }
    let mut out: Vec<u8> = Vec::new();
    let mut at: usize = 0;
    while at < raw.len() {
        let high = digit(raw[at])?;
        let low = digit(raw[at + 1])?;
        out.push((high << 4) | low);
        at += 2;
    }
    Some(out)
}

#[allow(dead_code)]
fn text_of(field: &str) -> Option<String> {
    String::from_utf8(bytes_of(field)?).ok()
}

#[allow(dead_code)]
fn bits_of(field: &str, digits: usize) -> Option<u64> {
    let raw = field.as_bytes();
    if raw.len() != digits {
        return None;
    }
    let mut bits: u64 = 0;
    for &byte in raw {
        bits = (bits << 4) | (digit(byte)? as u64);
    }
    Some(bits)
}

#[allow(dead_code)]
fn flag_of(field: &str) -> Option<bool> {
    if field == "1" {
        Some(true)
    } else if field == "0" {
        Some(false)
    } else {
        None
    }
}

#[allow(dead_code)]
fn rest_of(field: &str) -> Option<&str> {
    let raw = field.as_bytes();
    if raw.len() >= 1 && raw[0] == b'=' { Some(&field[1..]) } else { None }
}

fn hex_digit(nibble: u8) -> char {
    if nibble < 10 { (b'0' + nibble) as char } else { (b'a' + (nibble - 10)) as char }
}

#[allow(dead_code)]
fn hex_of(bytes: &[u8]) -> String {
    let mut out = String::new();
    for &byte in bytes {
        out.push(hex_digit(byte >> 4));
        out.push(hex_digit(byte & 15));
    }
    out
}

#[allow(dead_code)]
fn bits_text(bits: u64, digits: usize) -> String {
    let mut out = String::new();
    let mut left = digits;
    while left > 0 {
        left -= 1;
        out.push(hex_digit(((bits >> (left * 4)) & 15) as u8));
    }
    out
}

#[allow(dead_code)]
fn flag_text(flag: bool) -> String {
    if flag { format!("1") } else { format!("0") }
}

#[allow(dead_code)]
fn units_of(field: &str) -> Option<Vec<u16>> {
    let raw = field.as_bytes();
    if raw.len() % 4 != 0 {
        return None;
    }
    let mut out: Vec<u16> = Vec::new();
    let mut at: usize = 0;
    while at < raw.len() {
        let high = ((digit(raw[at])? as u16) << 4) | (digit(raw[at + 1])? as u16);
        let low = ((digit(raw[at + 2])? as u16) << 4) | (digit(raw[at + 3])? as u16);
        out.push((high << 8) | low);
        at += 4;
    }
    Some(out)
}

#[allow(dead_code)]
fn units_text(units: &[u16]) -> String {
    let mut out = String::new();
    for &unit in units {
        out.push(hex_digit((unit >> 12) as u8));
        out.push(hex_digit(((unit >> 8) & 15) as u8));
        out.push(hex_digit(((unit >> 4) & 15) as u8));
        out.push(hex_digit((unit & 15) as u8));
    }
    out
}

/// What stands at `at` up to the next `,` or `]`, which is where a list's item ends.
#[allow(dead_code)]
fn piece_of<'a>(text: &'a str, at: &mut usize) -> &'a str {
    let raw = text.as_bytes();
    let start = *at;
    while *at < raw.len() && raw[*at] != b',' && raw[*at] != b']' {
        *at += 1;
    }
    &text[start..*at]
}

#[allow(dead_code)]
fn take_list_i64(text: &str, at: &mut usize) -> Option<Vec<i64>> {
    let raw = text.as_bytes();
    let mut count: usize = 0;
    let mut digits: usize = 0;
    while *at < raw.len() && raw[*at] >= b'0' && raw[*at] <= b'9' {
        count = count * 10 + (raw[*at] - b'0') as usize;
        *at += 1;
        digits += 1;
    }
    if digits == 0 || *at >= raw.len() || raw[*at] != b'[' {
        return None;
    }
    *at += 1;
    let mut items: Vec<i64> = Vec::new();
    let mut index: usize = 0;
    while index < count {
        if index > 0 {
            if *at >= raw.len() || raw[*at] != b',' {
                return None;
            }
            *at += 1;
        }
        items.push(take_i64(text, at)?);
        index += 1;
    }
    if *at >= raw.len() || raw[*at] != b']' {
        return None;
    }
    *at += 1;
    Some(items)
}

#[allow(dead_code)]
fn whole_list_i64(field: &str) -> Option<Vec<i64>> {
    let mut at: usize = 0;
    let items = take_list_i64(field, &mut at)?;
    if at != field.len() {
        return None;
    }
    Some(items)
}

#[allow(dead_code)]
fn show_list_i64(items: &[i64]) -> String {
    let mut out = format!("{}[", items.len());
    let mut index: usize = 0;
    while index < items.len() {
        if index > 0 {
            out.push(',');
        }
        let shown = format!("{}", items[index]);
        out.push_str(shown.as_str());
        index += 1;
    }
    out.push(']');
    out
}

#[allow(dead_code)]
fn take_i64(text: &str, at: &mut usize) -> Option<i64> {
    let piece = piece_of(text, at);
    Some(piece.parse::<i64>().ok()?)
}

#[allow(dead_code)]
fn take_list_list_i64(text: &str, at: &mut usize) -> Option<Vec<Vec<i64>>> {
    let raw = text.as_bytes();
    let mut count: usize = 0;
    let mut digits: usize = 0;
    while *at < raw.len() && raw[*at] >= b'0' && raw[*at] <= b'9' {
        count = count * 10 + (raw[*at] - b'0') as usize;
        *at += 1;
        digits += 1;
    }
    if digits == 0 || *at >= raw.len() || raw[*at] != b'[' {
        return None;
    }
    *at += 1;
    let mut items: Vec<Vec<i64>> = Vec::new();
    let mut index: usize = 0;
    while index < count {
        if index > 0 {
            if *at >= raw.len() || raw[*at] != b',' {
                return None;
            }
            *at += 1;
        }
        items.push(take_list_i64(text, at)?);
        index += 1;
    }
    if *at >= raw.len() || raw[*at] != b']' {
        return None;
    }
    *at += 1;
    Some(items)
}

#[allow(dead_code)]
fn whole_list_list_i64(field: &str) -> Option<Vec<Vec<i64>>> {
    let mut at: usize = 0;
    let items = take_list_list_i64(field, &mut at)?;
    if at != field.len() {
        return None;
    }
    Some(items)
}

#[allow(dead_code)]
fn show_list_list_i64(items: &[Vec<i64>]) -> String {
    let mut out = format!("{}[", items.len());
    let mut index: usize = 0;
    while index < items.len() {
        if index > 0 {
            out.push(',');
        }
        let shown = show_list_i64(items[index].as_slice());
        out.push_str(shown.as_str());
        index += 1;
    }
    out.push(']');
    out
}

#[allow(dead_code)]
fn take_list_f64(text: &str, at: &mut usize) -> Option<Vec<f64>> {
    let raw = text.as_bytes();
    let mut count: usize = 0;
    let mut digits: usize = 0;
    while *at < raw.len() && raw[*at] >= b'0' && raw[*at] <= b'9' {
        count = count * 10 + (raw[*at] - b'0') as usize;
        *at += 1;
        digits += 1;
    }
    if digits == 0 || *at >= raw.len() || raw[*at] != b'[' {
        return None;
    }
    *at += 1;
    let mut items: Vec<f64> = Vec::new();
    let mut index: usize = 0;
    while index < count {
        if index > 0 {
            if *at >= raw.len() || raw[*at] != b',' {
                return None;
            }
            *at += 1;
        }
        items.push(take_f64(text, at)?);
        index += 1;
    }
    if *at >= raw.len() || raw[*at] != b']' {
        return None;
    }
    *at += 1;
    Some(items)
}

#[allow(dead_code)]
fn whole_list_f64(field: &str) -> Option<Vec<f64>> {
    let mut at: usize = 0;
    let items = take_list_f64(field, &mut at)?;
    if at != field.len() {
        return None;
    }
    Some(items)
}

#[allow(dead_code)]
fn show_list_f64(items: &[f64]) -> String {
    let mut out = format!("{}[", items.len());
    let mut index: usize = 0;
    while index < items.len() {
        if index > 0 {
            out.push(',');
        }
        let shown = bits_text(items[index].to_bits(), 16);
        out.push_str(shown.as_str());
        index += 1;
    }
    out.push(']');
    out
}

#[allow(dead_code)]
fn take_f64(text: &str, at: &mut usize) -> Option<f64> {
    let piece = piece_of(text, at);
    Some(f64::from_bits(bits_of(piece, 16)?))
}

fn answer(fields: &[&str]) -> Option<String> {
    let name = fields[1];
    if name == "chunk" {
        if fields.len() != 4 {
            return None;
        }
        let a0: Vec<i64> = whole_list_i64(fields[2])?;
        let a1: i64 = fields[3].parse::<i64>().ok()?;
        return match port::chunk(a0.as_slice(), a1) {
            Ok(value) => Some(format!("ok\t{}", show_list_list_i64(value.as_slice()))),
            Err(message) => Some(format!("err\t{}", hex_of(message.as_bytes()))),
        };
    }
    if name == "page_count" {
        if fields.len() != 4 {
            return None;
        }
        let a0: i64 = fields[2].parse::<i64>().ok()?;
        let a1: i64 = fields[3].parse::<i64>().ok()?;
        return match port::page_count(a0, a1) {
            Ok(value) => Some(format!("ok\t{}", format!("{}", value))),
            Err(message) => Some(format!("err\t{}", hex_of(message.as_bytes()))),
        };
    }
    if name == "mean" {
        if fields.len() != 3 {
            return None;
        }
        let a0: Vec<f64> = whole_list_f64(fields[2])?;
        return match port::mean(a0.as_slice()) {
            Ok(value) => Some(format!("ok\t{}", bits_text(value.to_bits(), 16))),
            Err(message) => Some(format!("err\t{}", hex_of(message.as_bytes()))),
        };
    }
    None
}

// It returns an exit code so that Rattle's bootstrap, which wants one of `main`, can build it too.
fn main() -> std::process::ExitCode {
    let input = std::io::stdin();
    let mut line = String::new();
    loop {
        line.clear();
        match input.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(_) => break,
        }
        let text = line.trim_end_matches('\n');
        if text.is_empty() {
            continue;
        }
        let fields: Vec<&str> = text.split('\t').collect();
        if fields.len() < 2 {
            println!("{}\tbad", fields[0]);
            continue;
        }
        match answer(fields.as_slice()) {
            Some(result) => println!("{}\t{}", fields[0], result),
            None => println!("{}\tbad", fields[0]),
        }
    }
    std::process::ExitCode::SUCCESS
}
