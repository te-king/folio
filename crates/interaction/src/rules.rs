//! Rules shared by provider grants, generated panels and file names.

/// Names are safe as HTML attribute values and expression identifiers.
/// The excluded words name the built-in form fields.
pub fn valid_name(s: &str) -> bool {
    (1..=24).contains(&s.len())
        && s.as_bytes()[0].is_ascii_lowercase()
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        && !matches!(s, "query" | "prefix" | "title")
}

/// Control characters and bidirectional overrides can disguise displayed text.
pub fn unsafe_char(c: char) -> bool {
    c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub min: i64,
    pub max: i64,
    pub step: i64,
}
impl Range {
    const LIMIT: i64 = 1_000_000;

    /// The maximum must be reachable, so clamped steps always stay aligned.
    fn valid(self) -> bool {
        self.min >= -Self::LIMIT
            && self.max <= Self::LIMIT
            && self.min < self.max
            && self.step > 0
            && (self.max - self.min) % self.step == 0
    }
    /// An invalid range accepts nothing.
    pub fn accepts(self, value: i64) -> bool {
        self.valid()
            && (self.min..=self.max).contains(&value)
            && (value - self.min) % self.step == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_require_reachable_bounded_values() {
        let range = |min, max, step| Range { min, max, step };
        assert!(range(-5, 5, 5).accepts(0));
        assert!(range(-1_000_000, 1_000_000, 1).accepts(1_000_000));
        for (r, value) in [
            (range(-5, 5, 5), 1),
            (range(0, 9, 2), 2),
            (range(0, 5, 0), 0),
            (range(0, 5, -1), 0),
            (range(5, 5, 1), 5),
            (range(-1_000_001, 0, 1), 0),
            (range(0, 1_000_001, 1), 0),
            (range(i64::MIN, i64::MAX, 1), 0),
            (range(0, 5, 1), i64::MIN),
        ] {
            assert!(!r.accepts(value), "{r:?} {value}");
        }
    }
}
