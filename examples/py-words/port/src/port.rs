//! The port of `src/textkit/words.py`: `chunk`, `page_count` and `mean`.
//!
//! Python habits kept on purpose: `//` floors, and `sum` of floats carries a correction term
//! (CPython 3.12 and later), so `mean` is not a plain running total.

/// Port of `chunk` (`src/textkit/words.py:31`).
///
/// Return `Err` where the original throws, with the error's class before a colon.
pub fn chunk(items: &[i64], size: i64) -> Result<Vec<Vec<i64>>, String> {
    if size <= 0 {
        return Err(format!("ValueError: size must be positive"));
    }
    let mut chunks: Vec<Vec<i64>> = Vec::new();
    let mut current: Vec<i64> = Vec::new();
    for &item in items {
        current.push(item);
        if current.len() as i64 == size {
            chunks.push(current);
            current = Vec::new();
        }
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    Ok(chunks)
}

/// Port of `page_count` (`src/textkit/words.py:38`).
///
/// Return `Err` where the original throws, with the error's class before a colon.
pub fn page_count(total: i64, per_page: i64) -> Result<i64, String> {
    if per_page == 0 {
        return Err(format!("ZeroDivisionError: integer division or modulo by zero"));
    }
    // `-(-total // per_page)` is the quotient rounded up: one more than the truncated one
    // where there is a remainder and the true quotient is positive.
    let quotient = total / per_page;
    let rest = total % per_page;
    if rest != 0 && ((rest < 0) == (per_page < 0)) {
        return Ok(quotient + 1);
    }
    Ok(quotient)
}

/// Port of `mean` (`src/textkit/words.py:43`).
///
/// Return `Err` where the original throws, with the error's class before a colon.
pub fn mean(values: &[f64]) -> Result<f64, String> {
    if values.is_empty() {
        return Err(format!("ZeroDivisionError: division by zero"));
    }
    // CPython's `sum` keeps what each addition rounds away, and adds it back at the end.
    let mut total: f64 = 0.0;
    let mut carry: f64 = 0.0;
    for &value in values {
        let next: f64 = total + value;
        if total.abs() >= value.abs() {
            carry += (total - next) + value;
        } else {
            carry += (value - next) + total;
        }
        total = next;
    }
    if carry != 0.0 && carry.is_finite() {
        total += carry;
    }
    Ok(total / values.len() as f64)
}
