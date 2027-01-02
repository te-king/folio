//! Numbers with decimals, and how to find them in the text of a program.
const SCALE: i128 = 1_000_000;
/// Enough for any amount a person reads, and safe to multiply.
const MAX: i128 = 1_000_000_000_000_000 * SCALE;

/// Exact to six decimals. Results that are too large are nothing at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Decimal(i128);
impl From<bool> for Decimal {
    fn from(value: bool) -> Self {
        Self(if value { SCALE } else { 0 })
    }
}
impl Decimal {
    pub const ZERO: Self = Self(0);

    fn checked(value: i128) -> Option<Self> {
        (value.abs() <= MAX).then_some(Self(value))
    }
    pub fn whole(value: i64) -> Option<Self> {
        Self::checked(i128::from(value) * SCALE)
    }
    /// Digits, with an optional point and more digits.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let (whole, part) = match text.split_once('.') {
            Some((whole, part)) if !part.is_empty() => (whole, part),
            Some(_) => return None,
            None => (text, ""),
        };
        let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
        if whole.is_empty() || whole.len() > 18 || !digits(whole) || !digits(part) {
            return None;
        }
        let part: String = part.chars().chain("000000".chars()).take(6).collect();
        Self::checked(whole.parse::<i128>().ok()? * SCALE + part.parse::<i128>().ok()?)
    }
    pub(crate) fn add(self, other: Self) -> Option<Self> {
        Self::checked(self.0 + other.0)
    }
    pub(crate) fn subtract(self, other: Self) -> Option<Self> {
        Self::checked(self.0 - other.0)
    }
    pub(crate) fn multiply(self, other: Self) -> Option<Self> {
        Self::checked(round(self.0.checked_mul(other.0)?, SCALE))
    }
    pub(crate) fn divide(self, other: Self) -> Option<Self> {
        if other.0 == 0 {
            return None;
        }
        Self::checked(round(self.0 * SCALE, other.0))
    }

    /// A whole number, or two decimals. Small ones show up to four.
    pub fn show(self, comma: bool) -> String {
        let places = if self.0.abs() < SCALE { 4 } else { 2 };
        let unit = 10_i128.pow(places);
        let value = round(self.0, SCALE / unit);
        let sign = if value < 0 { "-" } else { "" };
        let (whole, part) = (value.abs() / unit, value.abs() % unit);
        if part == 0 {
            return format!("{sign}{whole}");
        }
        let mut part = format!("{part:0width$}", width = places as usize);
        while part.len() > 2 && part.ends_with('0') {
            part.pop();
        }
        let point = if comma { ',' } else { '.' };
        format!("{sign}{whole}{point}{part}")
    }
}
/// Divide, and round halves away from zero.
fn round(value: i128, by: i128) -> i128 {
    let (quotient, rest) = (value / by, value % by);
    if 2 * rest.abs() >= by.abs() {
        quotient + if (value < 0) == (by < 0) { 1 } else { -1 }
    } else {
        quotient
    }
}

/// The numbers in a text, in order. `comma` says how the user's language writes
/// decimals. It only decides where a text alone does not: 1,234 is either a
/// thousand or a little more than one. Dates, versions and codes such as A4 are
/// not numbers.
pub fn numbers(text: &str, comma: bool) -> Vec<Decimal> {
    let chars: Vec<char> = text.chars().collect();
    let digit = |i: usize| chars.get(i).is_some_and(char::is_ascii_digit);
    let mut found = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if !digit(i) {
            i += 1;
            continue;
        }
        let start = i;
        while digit(i) || i > start && separator(chars[i]) && digit(i + 1) {
            i += 1;
            if i == chars.len() {
                break;
            }
        }
        let before = |n: usize| start.checked_sub(n).map(|i| chars[i]);
        let letter = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
        if letter(before(1)) {
            continue;
        }
        let Some(number) = read(&chars[start..i], comma) else {
            continue;
        };
        // The minus can stand before a currency. Between words it is a hyphen.
        let currency = before(1).is_some_and(|c| "$€£¥₹₩₽₺₴₫฿₪".contains(c));
        let sign = if currency { 2 } else { 1 };
        let minus = before(sign).is_some_and(|c| matches!(c, '-' | '−'));
        let negative = minus && !letter(before(sign + 1));
        found.push(if negative { Decimal(-number.0) } else { number });
    }
    found
}
/// Apostrophes and narrow spaces only ever group digits.
fn separator(c: char) -> bool {
    matches!(
        c,
        '.' | ',' | '\'' | '’' | '\u{a0}' | '\u{202f}' | '\u{2009}'
    )
}
fn read(number: &[char], comma: bool) -> Option<Decimal> {
    let separators: Vec<_> = (0..number.len())
        .filter(|&i| separator(number[i]))
        .collect();
    let after = |i: usize| {
        let next = separators.iter().find(|&&j| j > i);
        next.copied().unwrap_or(number.len()) - i - 1
    };
    let last = separators.last().copied();
    let count = |c: char| separators.iter().filter(|&&i| number[i] == c).count();
    let decimal = last.filter(|&i| {
        let c = number[i];
        let point = if comma { ',' } else { '.' };
        let thousands = after(i) == 3 && i <= 3 && number[0] != '0';
        match c {
            '.' | ',' if count(c) > 1 => false,
            '.' | ',' if separators.len() > 1 => true,
            '.' | ',' => c == point || !thousands,
            _ => false,
        }
    });
    // Every other separator has to group three digits.
    let mut groups = separators.iter().filter(|&&i| Some(i) != decimal);
    let first = separators.first().copied().unwrap_or(0);
    let kind = groups.clone().next().map(|&i| number[i]);
    if kind.is_some() && first > 3 || !groups.all(|&i| after(i) == 3 && Some(number[i]) == kind) {
        return None;
    }
    let text: String = (0..number.len())
        .filter_map(|i| match number[i] {
            _ if Some(i) == decimal => Some('.'),
            c if separator(c) => None,
            c => Some(c),
        })
        .collect();
    Decimal::parse(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(text: &str, comma: bool) -> Vec<String> {
        let found = numbers(text, comma);
        found.into_iter().map(|n| n.show(false)).collect()
    }

    #[test]
    fn finds_numbers_as_people_write_them() {
        for (text, expected) in [
            ("35 each, 10 in a box", vec!["35", "10"]),
            ("Total: €1,200.50", vec!["1200.50"]),
            ("1.200,50 €", vec!["1200.50"]),
            ("1\u{202f}200,5 and 1’000’000", vec!["1200.50", "1000000"]),
            ("1,234,567", vec!["1234567"]),
            ("-5, −6.25, -$7, (8)", vec!["-5", "-6.25", "-7", "8"]),
            ("3-4 days, 20%", vec!["3", "4", "20"]),
            ("0,125", vec!["0.125"]),
            ("A4, v2, 10.10.2024, 1.2.3, 12,34,56", vec![]),
            ("4111111111111111111111", vec![]),
            ("none.", vec![]),
            ("It costs 12.", vec!["12"]),
        ] {
            assert_eq!(shown(text, false), expected, "{text}");
        }
        // Only the language can tell.
        assert_eq!(shown("1,234 1.234", false), ["1234", "1.23"]);
        assert_eq!(shown("1,234 1.234", true), ["1.23", "1234"]);
        assert_eq!(shown("2,5 2.5", true), ["2.50", "2.50"]);
    }

    #[test]
    fn arithmetic_is_exact_and_never_wraps() {
        let n = |s| Decimal::parse(s).unwrap();
        assert_eq!(n("0.1").add(n("0.2")), Some(n("0.3")));
        assert_eq!(n("19.99").multiply(n("3")).unwrap().show(false), "59.97");
        assert_eq!(n("2").divide(n("3")).unwrap().show(true), "0,6667");
        assert_eq!(n("7").divide(n("2")).unwrap().show(false), "3.50");
        let minus = Decimal::ZERO.subtract(n("0.005")).unwrap();
        assert_eq!(minus.show(false), "-0.005");
        assert_eq!(
            Decimal::ZERO.subtract(n("2.005")).unwrap().show(false),
            "-2.01"
        );
        assert_eq!(n("1").divide(Decimal::ZERO), None);
        let large = n("999999999999999");
        assert_eq!(large.multiply(large), None);
        assert_eq!(large.add(n("2")), None);
        for bad in ["", ".5", "5.", "1e3", "1.2.3", "9999999999999999999"] {
            assert_eq!(Decimal::parse(bad), None, "{bad}");
        }
    }
}
