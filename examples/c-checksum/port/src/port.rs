//! The port of `src/checksum.c`.
//!
//! C habits kept on purpose: a string ends at its first NUL, FNV-1a's multiplication wraps, and
//! `-LONG_MIN` stays `LONG_MIN`, as the compiled original leaves it.

const MOD_ADLER: u32 = 65521;

/// Port of `uint32_t adler32(const char *data)` (`src/checksum.c:5`).
///
/// `data`: the bytes of the C string, without its NUL; `None` for a null pointer.
pub fn adler32(data: Option<&[u8]>) -> u32 {
    let bytes = match data {
        Some(bytes) => bytes,
        None => return 0,
    };
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for &byte in bytes {
        if byte == 0 {
            break;
        }
        a = (a + byte as u32) % MOD_ADLER;
        b = (b + a) % MOD_ADLER;
    }
    (b << 16) | a
}

/// Port of `uint32_t fnv1a(const char *data)` (`src/checksum.c:15`).
///
/// `data`: the bytes of the C string, without its NUL; `None` for a null pointer.
pub fn fnv1a(data: Option<&[u8]>) -> u32 {
    let mut hash: u32 = 2166136261;
    let bytes = match data {
        Some(bytes) => bytes,
        None => return hash,
    };
    for &byte in bytes {
        if byte == 0 {
            break;
        }
        hash ^= byte as u32;
        hash = hash.wrapping_mul(16777619);
    }
    hash
}

/// Port of `int clamp(int value, int low, int high)` (`src/checksum.c:25`).
pub fn clamp(value: i32, low: i32, high: i32) -> i32 {
    if value < low {
        return low;
    }
    if value > high {
        return high;
    }
    value
}

/// Port of `long gcd(long a, long b)` (`src/checksum.c:31`).
pub fn gcd(a: i64, b: i64) -> i64 {
    let mut a = if a < 0 { a.wrapping_neg() } else { a };
    let mut b = if b < 0 { b.wrapping_neg() } else { b };
    while b != 0 {
        // `LONG_MIN % -1` traps in the original, so no recorded case has it. Any other `x % -1` is 0.
        let rest = if b == -1 { 0 } else { a % b };
        a = b;
        b = rest;
    }
    a
}

/// Port of `double mean3(double a, double b, double c)` (`src/checksum.c:42`).
pub fn mean3(a: f64, b: f64, c: f64) -> f64 {
    (a + b + c) / 3.0
}
