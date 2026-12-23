//! The request-scoped placeholder↔value mapping (plan D4) and the case-insensitive
//! leftmost-longest matcher (plan D5).

use std::collections::HashMap;
use std::fmt;

use zeroize::{Zeroize, Zeroizing};

use crate::placeholder;

/// Lowercases a value the same way the matcher folds text (plan D5).
pub(crate) fn fold_value(s: &str) -> String {
    s.chars().flat_map(char::to_lowercase).collect()
}

/// One placeholder↔value pair. Values are zeroized when dropped.
pub(crate) struct Entry {
    pub(crate) type_label: String,
    pub(crate) number: u32,
    pub(crate) value: Zeroizing<String>,
    pub(crate) folded: Zeroizing<String>,
    /// A number or boolean masked in a data block cell (plan D9). It takes part in
    /// numbering and in restore, but it is never matched against text.
    pub(crate) cell_only: bool,
}

impl Entry {
    pub(crate) fn new(
        type_label: String,
        number: u32,
        value: Zeroizing<String>,
        cell_only: bool,
    ) -> Self {
        let folded = Zeroizing::new(fold_value(&value));
        Self {
            type_label,
            number,
            value,
            folded,
            cell_only,
        }
    }
}

/// Request-scoped placeholder↔value pairs. No `Clone`, no `Serialize`; `Debug` prints the
/// entry count only, and dropping it zeroizes every value (plan D4, FR-032).
pub struct Mapping {
    entries: Vec<Entry>,
    index: HashMap<char, Vec<usize>>,
    labels: Vec<String>,
}

impl Mapping {
    pub(crate) fn empty() -> Self {
        Self {
            entries: Vec::new(),
            index: HashMap::new(),
            labels: Vec::new(),
        }
    }

    pub(crate) fn new(entries: Vec<Entry>) -> Self {
        let mut index: HashMap<char, Vec<usize>> = HashMap::new();
        for (i, entry) in entries.iter().enumerate() {
            // Cell-only values are restored by `find` but never matched in text.
            if entry.cell_only {
                continue;
            }
            if let Some(first) = entry.folded.chars().next() {
                index.entry(first).or_default().push(i);
            }
        }
        for bucket in index.values_mut() {
            bucket.sort_by_key(|&i| std::cmp::Reverse(entries[i].folded.chars().count()));
        }
        let mut labels: Vec<String> = Vec::new();
        for entry in &entries {
            if !labels.contains(&entry.type_label) {
                labels.push(entry.type_label.clone());
            }
        }
        labels.sort_by_key(|l| std::cmp::Reverse(l.len()));
        Self {
            entries,
            index,
            labels,
        }
    }

    /// Number of entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True when nothing was declared.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Distinct type labels in use, sorted longest first.
    pub(crate) fn labels(&self) -> &[String] {
        &self.labels
    }

    /// Looks up an entry by type label (ASCII case-insensitive) and number.
    pub(crate) fn find(&self, label: &str, number: u32) -> Option<&Entry> {
        self.entries
            .iter()
            .find(|e| e.number == number && e.type_label.eq_ignore_ascii_case(label))
    }

    /// Replaces every occurrence of every value, leftmost-longest, ignoring letter case.
    /// Returns `None` when nothing matched.
    pub(crate) fn replace_all(&self, text: &str) -> Option<String> {
        if self.entries.is_empty() || text.is_empty() {
            return None;
        }
        let folded = fold(text);
        let mut out = String::with_capacity(text.len());
        let mut last = 0usize;
        let mut k = 0usize;
        let mut changed = false;
        while k < folded.len() {
            if !folded[k].starts {
                k += 1;
                continue;
            }
            let Some(bucket) = self.index.get(&folded[k].ch) else {
                k += 1;
                continue;
            };
            let mut hit = None;
            for &ei in bucket {
                if let Some(next) = matches_at(&folded, k, &self.entries[ei].folded) {
                    hit = Some((ei, next));
                    break;
                }
            }
            let Some((ei, next)) = hit else {
                k += 1;
                continue;
            };
            let start = folded[k].start;
            let end = folded[next - 1].end;
            out.push_str(&text[last..start]);
            out.push_str(&placeholder::format(
                &self.entries[ei].type_label,
                self.entries[ei].number,
            ));
            last = end;
            let mut resume = next;
            while resume < folded.len() && folded[resume].start < end {
                resume += 1;
            }
            k = resume;
            changed = true;
        }
        if !changed {
            return None;
        }
        out.push_str(&text[last..]);
        Some(out)
    }

    /// True when any value occurs anywhere in `text`, ignoring letter case.
    pub(crate) fn contains_any(&self, text: &str) -> bool {
        if self.entries.is_empty() || text.is_empty() {
            return false;
        }
        let folded = fold(text);
        for k in 0..folded.len() {
            if !folded[k].starts {
                continue;
            }
            let Some(bucket) = self.index.get(&folded[k].ch) else {
                continue;
            };
            for &ei in bucket {
                if matches_at(&folded, k, &self.entries[ei].folded).is_some() {
                    return true;
                }
            }
        }
        false
    }

    /// Zeroizes every value. Called on drop; also usable explicitly.
    pub(crate) fn zeroize(&mut self) {
        for entry in &mut self.entries {
            entry.type_label.zeroize();
            entry.value.zeroize();
            entry.folded.zeroize();
        }
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        self.zeroize();
    }
}

impl fmt::Debug for Mapping {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Mapping")
            .field("entries", &self.entries.len())
            .finish()
    }
}

/// One character of folded text, with the byte span of the source character.
struct Folded {
    start: usize,
    end: usize,
    ch: char,
    /// True when this character is the first one produced by its source character.
    starts: bool,
}

fn fold(text: &str) -> Vec<Folded> {
    let mut out = Vec::with_capacity(text.len());
    for (i, c) in text.char_indices() {
        let end = i + c.len_utf8();
        let mut first = true;
        for lower in c.to_lowercase() {
            out.push(Folded {
                start: i,
                end,
                ch: lower,
                starts: first,
            });
            first = false;
        }
    }
    out
}

/// Returns the folded index just past the match when `needle` matches from `at`.
fn matches_at(folded: &[Folded], at: usize, needle: &str) -> Option<usize> {
    if needle.is_empty() {
        return None;
    }
    let mut k = at;
    for c in needle.chars() {
        if folded.get(k)?.ch != c {
            return None;
        }
        k += 1;
    }
    Some(k)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mapping(pairs: &[(&str, &str)]) -> Mapping {
        let entries = pairs
            .iter()
            .enumerate()
            .map(|(i, (label, value))| {
                Entry::new(
                    (*label).to_string(),
                    i as u32 + 1,
                    Zeroizing::new((*value).to_string()),
                    false,
                )
            })
            .collect();
        Mapping::new(entries)
    }

    #[test]
    fn replaces_ignoring_case() {
        let m = mapping(&[("EMPLOYEE", "Ana Ruiz")]);
        assert_eq!(
            m.replace_all("hello ANA RUIZ and ana ruiz"),
            Some("hello [EMPLOYEE_1] and [EMPLOYEE_1]".to_string())
        );
        assert_eq!(m.replace_all("nothing here"), None);
        assert!(m.contains_any("x Ana Ruiz y"));
        assert!(!m.contains_any("x Ana x"));
    }

    #[test]
    fn containment_prefers_the_longer_value() {
        let m = mapping(&[("EMPLOYEE", "Ana Ruiz"), ("COMPANY", "Ana Ruiz Consulting")]);
        assert_eq!(
            m.replace_all("Ana Ruiz Consulting"),
            Some("[COMPANY_2]".to_string())
        );
        assert_eq!(
            m.replace_all("Ana Ruiz works at Ana Ruiz Consulting"),
            Some("[EMPLOYEE_1] works at [COMPANY_2]".to_string())
        );
    }

    #[test]
    fn partial_overlap_removes_both_in_one_pass() {
        let m = mapping(&[("EMPLOYEE", "Ana Ruiz"), ("COMPANY", "Ruiz Corp")]);
        assert_eq!(
            m.replace_all("Ana Ruiz Corp"),
            Some("[EMPLOYEE_1] Corp".to_string())
        );
    }

    #[test]
    fn non_ascii_values_and_text() {
        let m = mapping(&[("EMPLOYEE", "José Álvarez")]);
        assert_eq!(
            m.replace_all("JOSÉ ÁLVAREZ wrote"),
            Some("[EMPLOYEE_1] wrote".to_string())
        );
    }

    #[test]
    fn lowercase_expansion_is_handled_at_char_boundaries() {
        // 'İ' lowercases to two characters; matching must not split it.
        let m = mapping(&[("VALUE", "i")]);
        assert_eq!(
            m.replace_all("İstanbul"),
            Some("[VALUE_1]stanbul".to_string())
        );
    }

    #[test]
    fn mapping_debug_and_zeroize() {
        let mut m = mapping(&[("EMPLOYEE", "Ana Ruiz")]);
        assert_eq!(m.len(), 1);
        assert!(!m.is_empty());
        assert_eq!(format!("{m:?}"), "Mapping { entries: 1 }");
        assert_eq!(
            m.find("employee", 1).map(|e| e.value.as_str()),
            Some("Ana Ruiz")
        );
        assert!(m.find("employee", 2).is_none());
        m.zeroize();
        assert!(m.entries[0].value.is_empty());
        assert!(m.entries[0].folded.is_empty());
    }

    #[test]
    fn cell_only_entries_are_not_matched_against_text() {
        let m = Mapping::new(vec![Entry::new(
            "VALUE".to_string(),
            7,
            Zeroizing::new("34".to_string()),
            true,
        )]);
        assert_eq!(m.len(), 1);
        assert!(!m.contains_any("34 items"));
        assert_eq!(m.replace_all("34 items"), None);
        assert_eq!(m.find("VALUE", 7).map(|e| e.value.as_str()), Some("34"));
        assert_eq!(m.labels().len(), 1);
        assert_eq!(m.labels()[0], "VALUE");
    }
}
