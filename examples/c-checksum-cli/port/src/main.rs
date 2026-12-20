//! The port of `src/main.c` with what it calls of `checksum.c` and `text.c`: a whole program.
//! Ordinary Rust with the standard library alone, so Rattle's Rust dialect reads it as it is.

const MOD_ADLER: u32 = 65521;

fn adler32(bytes: &[u8]) -> u32 {
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for &byte in bytes {
        a = (a + byte as u32) % MOD_ADLER;
        b = (b + a) % MOD_ADLER;
    }
    (b << 16) | a
}

fn fnv1a(bytes: &[u8]) -> u32 {
    let mut hash: u32 = 2166136261;
    for &byte in bytes {
        hash ^= byte as u32;
        hash = hash.wrapping_mul(16777619);
    }
    hash
}

/// C's `isspace` in the "C" locale.
fn is_space(byte: u8) -> bool {
    byte == b' ' || (byte >= 9 && byte <= 13)
}

fn count_words(bytes: &[u8]) -> usize {
    let mut count: usize = 0;
    let mut in_word = false;
    for &byte in bytes {
        if is_space(byte) {
            in_word = false;
        } else if !in_word {
            in_word = true;
            count += 1;
        }
    }
    count
}

fn main() {
    let mut arguments = std::env::args();
    arguments.next();
    for argument in arguments {
        let bytes = argument.as_bytes();
        println!("{} adler32={:08x} fnv1a={:08x} words={}", argument, adler32(bytes), fnv1a(bytes), count_words(bytes));
    }
}
