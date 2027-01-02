//! SNIA LTFS 2.5.1 §§7.5 and 9.2.18. Evaluate a non-NULL placement policy.
use super::{LIMIT, Name, Policy, Result, check_name};
use unicode_casefold::UnicodeCaseFold;
use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;

// Local work limit per decision. Each pattern byte can require a scan of
// the whole name (at most 255 graphemes). No recursive wildcard expansion.
const PATTERN_BYTES: usize = 16 * 1024;

fn fold(text: &str) -> impl Iterator<Item = char> + '_ {
    // Unicode D145, canonical caseless matching with full default folding.
    text.nfd().case_fold().nfd()
}

impl Policy {
    /// Test the size and name criteria for a new file on the index partition.
    /// Use a single decoded basename. Host input may be canonically decomposed.
    /// An empty pattern list has no match. A missing policy is handled by the
    /// caller. This decision neither authorizes a write nor checks old extents.
    pub fn matches_file(&self, name: &str, bytes: u64) -> Result<bool> {
        // Bound host input before normalization and policy text before validation.
        if name.len() > 4096 {
            return Err(LIMIT.into());
        }
        let name: String = name.nfc().collect();
        check_name(&name, Name::Component)?;
        let mut budget = PATTERN_BYTES;
        for pattern in &self.names {
            budget = budget.checked_sub(pattern.len()).ok_or(LIMIT)?;
            check_name(pattern, Name::Pattern)?;
        }
        if bytes >= self.size || self.names.is_empty() {
            return Ok(false);
        }

        // Literal runs may span a different number of graphemes after folding
        // (e.g. ß and SS). Wildcards still consume whole original graphemes.
        let mut folded = String::new();
        let mut boundaries = vec![0];
        for grapheme in name.graphemes(true) {
            folded.extend(fold(grapheme));
            boundaries.push(folded.len());
        }
        Ok(self
            .names
            .iter()
            .any(|pattern| matches(pattern, folded.as_bytes(), &boundaries)))
    }
}

fn matches(mut pattern: &str, name: &[u8], boundaries: &[usize]) -> bool {
    // Reachable byte offsets after each token. Only original boundaries can
    // become reachable. Work backwards for exact matches to avoid reuse.
    let mut reachable = vec![false; name.len() + 1];
    reachable[0] = true;
    while !pattern.is_empty() {
        if let Some(rest) = pattern.strip_prefix('*') {
            for pair in boundaries.windows(2) {
                reachable[pair[1]] |= reachable[pair[0]];
            }
            pattern = rest;
        } else if let Some(rest) = pattern.strip_prefix('?') {
            for pair in boundaries.windows(2).rev() {
                reachable[pair[1]] = reachable[pair[0]];
            }
            reachable[0] = false;
            pattern = rest;
        } else {
            let n = pattern.find(['*', '?']).unwrap_or(pattern.len());
            let literal: String = fold(&pattern[..n]).collect();
            for &end in boundaries.iter().rev() {
                reachable[end] = end.checked_sub(literal.len()).is_some_and(|start| {
                    reachable[start] && &name[start..end] == literal.as_bytes()
                });
            }
            pattern = &pattern[n..];
        }
    }
    reachable[name.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(names: &[&str]) -> Policy {
        Policy {
            size: 10,
            names: names.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn placement_requires_strict_size_and_any_matching_basename() {
        let p = policy(&["*.txt", "IMG_?.JPG"]);
        assert!(p.matches_file("img_4.jpg", 9).unwrap());
        assert!(p.matches_file(".txt", 1).unwrap());
        assert!(!p.matches_file("a.txt", 10).unwrap());
        assert!(!p.matches_file("a.txt", u64::MAX).unwrap());
        assert!(!p.matches_file("img_4.jpg.bak", 1).unwrap());
        assert!(!p.matches_file("img_.jpg", 1).unwrap());
        assert!(!policy(&[]).matches_file("a.txt", 1).unwrap());
        let mut zero = policy(&["*"]);
        zero.size = 0;
        assert!(!zero.matches_file("a", 0).unwrap());
    }

    #[test]
    fn wildcards_consume_original_graphemes_with_canonical_caseless_literals() {
        for (pattern, name, expected) in [
            ("?É", "👩‍🔬e\u{301}", true),
            ("?.txt", "q\u{301}.TXT", true),
            ("??", "🇩🇪", false),
            ("?*", "🇩🇪", true),
            ("?", "ß", true),
            ("??", "ß", false),
            ("s*", "ß", false),
            ("*s", "ß", false),
            ("*SS?", "Straße", true),
            ("Straße", "STRASSE", true),
            ("οΣ", "Ος", true),
            ("I", "ı", false),
            ("1", "①", false),
            ("[ab]", "a", false),
            ("a**b*?c", "abxc", true),
            ("a**b*?c", "abc", false),
        ] {
            assert_eq!(
                policy(&[pattern]).matches_file(name, 1).unwrap(),
                expected,
                "{pattern:?} vs {name:?}"
            );
        }
    }

    #[test]
    fn placement_bounds_work_and_validates_even_after_an_early_match() {
        for bad in ["", "a/b", "\0", &"x".repeat(256)] {
            assert!(policy(&["*"]).matches_file(bad, 1).is_err());
            assert!(policy(&["*", bad]).matches_file("x", 1).is_err());
        }
        let pattern = format!("{}b", "*a".repeat(127));
        assert!(
            !policy(&[&pattern])
                .matches_file(&"a".repeat(255), 1)
                .unwrap()
        );
        let mut huge = policy(&["*"]);
        huge.names = vec!["*".repeat(128); PATTERN_BYTES / 128 + 1];
        assert!(huge.matches_file("x", 1).is_err());
    }
}
