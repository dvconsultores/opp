//! Placeholder format, the tolerant scanner (plan D13) and random numbering (plan D11).

use std::collections::{HashMap, HashSet};

use crate::error::{OppError, Reason};

/// Number of draws for one placeholder before giving up (plan D11).
const MAX_DRAWS: usize = 10_000;

/// Smallest numbering range per type label (plan D11).
const BASE_RANGE: u32 = 9_999;

/// `^[A-Z][A-Z0-9_]{0,31}$` (data-model.md, Entity.type).
pub(crate) fn valid_type_label(s: &str) -> bool {
    if s.is_empty() || s.len() > 32 {
        return false;
    }
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_ascii_uppercase()
        && chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

/// `^[A-Za-z0-9_-]{1,64}$` (data-model.md, block name).
pub(crate) fn valid_block_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// `[TYPE_n]` (plan D13, FR-017).
pub(crate) fn format(label: &str, number: u32) -> String {
    format!("[{label}_{number}]")
}

/// One placeholder occurrence found in a text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ScanMatch {
    /// Byte offset of the first byte that is replaced.
    pub(crate) start: usize,
    /// Byte offset just past the last byte that is replaced.
    pub(crate) end: usize,
    /// Index into the `labels` slice given to [`scan`].
    pub(crate) label: usize,
    /// The number inside the placeholder.
    pub(crate) number: u32,
}

/// Finds placeholders of the given type labels in `text` (plan D13).
///
/// A bracketed placeholder replaces the whole bracketed span; without both brackets only
/// the `TYPE_n` core is replaced. Matches never start or end inside a longer word.
pub(crate) fn scan(text: &str, labels: &[&str]) -> Vec<ScanMatch> {
    let mut out = Vec::new();
    if labels.is_empty() || text.is_empty() {
        return out;
    }
    let mut order: Vec<usize> = (0..labels.len()).collect();
    order.sort_by_key(|&k| std::cmp::Reverse(labels[k].len()));
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'[' {
            if let Some(m) = bracketed_at(text, i, labels, &order) {
                let end = m.end;
                out.push(m);
                i = end;
                continue;
            }
        }
        if let Some(m) = core_at(text, i, labels, &order) {
            let end = m.end;
            out.push(m);
            i = end;
            continue;
        }
        i += 1;
    }
    out
}

fn is_word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn skip_spaces(text: &str, mut at: usize) -> usize {
    let bytes = text.as_bytes();
    while let Some(b) = bytes.get(at) {
        if b.is_ascii_whitespace() {
            at += 1;
        } else {
            break;
        }
    }
    at
}

/// Reads a positive decimal number without leading zeros starting at `at`.
fn read_number(text: &str, at: usize) -> Option<(u32, usize)> {
    let bytes = text.as_bytes();
    let first = *bytes.get(at)?;
    if !(b'1'..=b'9').contains(&first) {
        return None;
    }
    let mut end = at + 1;
    while let Some(b) = bytes.get(end) {
        if b.is_ascii_digit() {
            end += 1;
        } else {
            break;
        }
    }
    let number = text.get(at..end)?.parse::<u32>().ok()?;
    Some((number, end))
}

fn core_at(text: &str, i: usize, labels: &[&str], order: &[usize]) -> Option<ScanMatch> {
    if !text.is_char_boundary(i) {
        return None;
    }
    if let Some(prev) = text[..i].chars().next_back() {
        if is_word_char(prev) {
            return None;
        }
    }
    for &li in order {
        let label = labels[li];
        let Some(candidate) = text.get(i..i + label.len()) else {
            continue;
        };
        if !candidate.eq_ignore_ascii_case(label) {
            continue;
        }
        let after_label = i + label.len();
        if text.as_bytes().get(after_label) != Some(&b'_') {
            continue;
        }
        let Some((number, end)) = read_number(text, after_label + 1) else {
            continue;
        };
        if let Some(after) = text[end..].chars().next() {
            if is_word_char(after) {
                continue;
            }
        }
        return Some(ScanMatch {
            start: i,
            end,
            label: li,
            number,
        });
    }
    None
}

fn bracketed_at(text: &str, i: usize, labels: &[&str], order: &[usize]) -> Option<ScanMatch> {
    let start = i;
    debug_assert_eq!(text.as_bytes().get(start), Some(&b'['));
    let label_start = skip_spaces(text, start + 1);
    for &li in order {
        let label = labels[li];
        let Some(candidate) = text.get(label_start..label_start + label.len()) else {
            continue;
        };
        if !candidate.eq_ignore_ascii_case(label) {
            continue;
        }
        let after_label = label_start + label.len();
        let separator_end = match text.as_bytes().get(after_label) {
            Some(b'_') => after_label + 1,
            Some(b) if b.is_ascii_whitespace() => skip_spaces(text, after_label),
            _ => continue,
        };
        let Some((number, digits_end)) = read_number(text, separator_end) else {
            continue;
        };
        let close = skip_spaces(text, digits_end);
        if text.as_bytes().get(close) != Some(&b']') {
            continue;
        }
        return Some(ScanMatch {
            start,
            end: close + 1,
            label: li,
            number,
        });
    }
    None
}

/// Number range for one type label (plan D11).
fn range_for(entries: u32, reserved: u32) -> u32 {
    BASE_RANGE.max(entries.saturating_add(reserved).saturating_mul(10))
}

/// Draws a uniform integer in `1..=upper` from the operating system (plan D11).
pub(crate) fn draw_in_range(upper: u32) -> Result<u32, OppError> {
    let range = u64::from(upper.max(1));
    let span = 1u64 << 32;
    let limit = span - (span % range);
    let mut buf = [0u8; 4];
    loop {
        getrandom::fill(&mut buf).map_err(|_| OppError::new(Reason::MaskingFailed))?;
        let x = u64::from(u32::from_ne_bytes(buf));
        if x < limit {
            return Ok((x % range + 1) as u32);
        }
    }
}

/// Assigns one random number to each entry, avoiding numbers already used for the same
/// label in this request and numbers reserved by placeholder-like text in the request.
///
/// `entry_labels` is one label per entry, in entry order.
pub(crate) fn assign_numbers(
    entry_labels: &[&str],
    reserved: &HashMap<String, HashSet<u32>>,
) -> Result<Vec<u32>, OppError> {
    let mut counts: HashMap<&str, u32> = HashMap::new();
    for &label in entry_labels {
        let counter = counts.entry(label).or_insert(0);
        *counter = counter.saturating_add(1);
    }
    let mut uppers: HashMap<&str, u32> = HashMap::new();
    for (&label, &count) in &counts {
        let reserved_count = reserved
            .get(label)
            .map_or(0, |set| u32::try_from(set.len()).unwrap_or(u32::MAX));
        uppers.insert(label, range_for(count, reserved_count));
    }
    let mut used: HashMap<&str, HashSet<u32>> = HashMap::new();
    let mut out = Vec::with_capacity(entry_labels.len());
    for &label in entry_labels {
        let upper = uppers.get(label).copied().unwrap_or(BASE_RANGE);
        let taken = used.entry(label).or_default();
        let mut chosen = None;
        for _ in 0..MAX_DRAWS {
            let candidate = draw_in_range(upper)?;
            if taken.contains(&candidate) {
                continue;
            }
            if reserved
                .get(label)
                .is_some_and(|set| set.contains(&candidate))
            {
                continue;
            }
            chosen = Some(candidate);
            break;
        }
        let Some(number) = chosen else {
            return Err(OppError::new(Reason::MaskingFailed));
        };
        taken.insert(number);
        out.push(number);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels<'a>(list: &[&'a str]) -> Vec<&'a str> {
        list.to_vec()
    }

    fn only_match(text: &str, labels: &[&str]) -> (usize, usize, usize, u32) {
        let matches = scan(text, labels);
        assert_eq!(
            matches.len(),
            1,
            "expected one match in {text:?}: {matches:?}"
        );
        let m = matches[0];
        (m.start, m.end, m.label, m.number)
    }

    #[test]
    fn type_label_and_block_name_rules() {
        for good in [
            "A",
            "EMPLOYEE",
            "A_B_C",
            "VALUE_2",
            "ABCDEFGHIJKLMNOPQRSTUVWXYZ_01234",
        ] {
            assert!(valid_type_label(good), "{good}");
        }
        for bad in ["", "employee", "1ABC", "_ABC", "A B", "ABC-1", "ÉCOLE"] {
            assert!(!valid_type_label(bad), "{bad}");
        }
        assert!(!valid_type_label(&"A".repeat(33)));
        assert!(valid_type_label(&format!("A{}", "B".repeat(31))));
    }

    #[test]
    fn format_is_bracketed() {
        assert_eq!(format("EMPLOYEE", 4821), "[EMPLOYEE_4821]");
        assert_eq!(format("VALUE", 1), "[VALUE_1]");
    }

    #[test]
    fn contract_response_table() {
        let ls = labels(&["EMPLOYEE"]);
        // exact form: the whole bracketed span is replaced
        let (s, e, l, n) = only_match("Hello [EMPLOYEE_4821] there", &ls);
        assert_eq!((s, e, l, n), (6, 21, 0, 4821));
        // lower case
        let (s, e, _, n) = only_match("Hello [employee_4821] there", &ls);
        assert_eq!((s, e, n), (6, 21, 4821));
        // no brackets
        let (s, e, _, n) = only_match("Hello EMPLOYEE_4821 there", &ls);
        assert_eq!((s, e, n), (6, 19, 4821));
        // space instead of underscore, inside brackets
        let (s, e, _, n) = only_match("Hello [EMPLOYEE 4821] there", &ls);
        assert_eq!((s, e, n), (6, 21, 4821));
        // spaces inside the brackets
        let (s, e, _, n) = only_match("Hello [ EMPLOYEE_4821 ] there", &ls);
        assert_eq!((s, e, n), (6, 23, 4821));
        // no brackets, space: not a placeholder
        assert!(scan("Hello EMPLOYEE 4821 there", &ls).is_empty());
        // different token: number is 48210, so the mapping lookup will miss
        let (_, _, _, n) = only_match("[EMPLOYEE_48210]", &ls);
        assert_eq!(n, 48210);
        let (_, e, _, n) = only_match("EMPLOYEE_48210", &ls);
        assert_eq!((e, n), (14, 48210));
        // followed by a letter: not a placeholder
        assert!(scan("EMPLOYEE_4821x", &ls).is_empty());
        // lone bracket: core only
        let (s, e, _, n) = only_match("[EMPLOYEE_4821", &ls);
        assert_eq!((s, e, n), (1, 14, 4821));
    }

    #[test]
    fn boundaries_are_respected() {
        let ls = labels(&["EMPLOYEE"]);
        assert!(scan("xEMPLOYEE_1", &ls).is_empty());
        assert!(scan("_EMPLOYEE_1", &ls).is_empty());
        assert!(scan("1EMPLOYEE_1", &ls).is_empty());
        assert_eq!(scan("(EMPLOYEE_1)", &ls).len(), 1);
        assert_eq!(scan("EMPLOYEE_1 ", &ls).len(), 1);
        assert_eq!(scan("ÉEMPLOYEE_1", &ls).len(), 1);
    }

    #[test]
    fn longest_type_label_first() {
        let ls = labels(&["A", "A_B"]);
        let (_, _, l, n) = only_match("[A_B_3]", &ls);
        assert_eq!((l, n), (1, 3));
        let ls = labels(&["EMPLOYEE", "EMPLOYEE_2"]);
        let (_, _, l, n) = only_match("[EMPLOYEE_2_5]", &ls);
        assert_eq!((l, n), (1, 5));
        // EMPLOYEE alone must not swallow "EMPLOYEE_2" as number 2 of EMPLOYEE
        assert!(scan("[A_EMPLOYEE_2x]", &labels(&["EMPLOYEE"])).is_empty());
    }

    #[test]
    fn several_placeholders() {
        let ls = labels(&["EMPLOYEE", "COMPANY"]);
        let found = scan("[EMPLOYEE_1] works at [COMPANY_22]", &ls);
        assert_eq!(found.len(), 2);
        assert_eq!((found[0].number, found[0].label), (1, 0));
        assert_eq!((found[1].number, found[1].label), (22, 1));
    }

    #[test]
    fn numbers_have_no_leading_zero_and_fit() {
        let ls = labels(&["V"]);
        assert!(scan("V_0", &ls).is_empty());
        assert!(scan("V_01", &ls).is_empty());
        assert!(scan("V_99999999999", &ls).is_empty());
        assert_eq!(scan("V_4294967295", &ls).len(), 1);
    }

    #[test]
    fn draw_stays_in_range() {
        for _ in 0..2_000 {
            let n = draw_in_range(10).unwrap();
            assert!((1..=10).contains(&n));
        }
        let n = draw_in_range(1).unwrap();
        assert_eq!(n, 1);
    }

    #[test]
    fn assigned_numbers_are_unique_and_avoid_reserved() {
        let mut reserved: HashMap<String, HashSet<u32>> = HashMap::new();
        reserved.insert("EMPLOYEE".to_string(), [7u32, 8, 9].into_iter().collect());
        let entry_labels = ["EMPLOYEE"; 5];
        let numbers = assign_numbers(&entry_labels, &reserved).unwrap();
        assert_eq!(numbers.len(), 5);
        let unique: HashSet<u32> = numbers.iter().copied().collect();
        assert_eq!(unique.len(), 5);
        for n in &numbers {
            assert!(!(7..=9).contains(n), "{n} is reserved");
            assert!((1..=9_999).contains(n));
        }
    }

    #[test]
    fn range_grows_with_entries() {
        assert_eq!(range_for(1, 0), 9_999);
        assert_eq!(range_for(1_000, 0), 10_000);
        assert_eq!(range_for(1_000, 50), 10_500);
    }
}
