use regex::Regex;
use std::collections::HashMap;
use std::sync::OnceLock;

/// A detected mathematical statement header (Theorem, Lemma, Proposition, Corollary, Definition,
/// Conjecture, Axiom, Claim, Remark, Example) inside a passage chunk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedStatement {
    /// Canonical lowercase kind:
    /// `"theorem" | "lemma" | "proposition" | "corollary" | "definition" | "conjecture" | "axiom" | "claim" | "remark" | "example"`.
    pub kind: &'static str,
    /// Human-readable short badge, e.g. `"Theorem 3.2 (Riesz Representation)"` or `"Remark 2.1"`.
    pub label: String,
    /// Byte offset where this statement header starts inside the original input `&str`.
    pub byte_offset: usize,
}

const STATEMENT_KEYWORDS_PATTERN: &str = "Theorem|Teorema|Th[eé]or[eè]me|Satz|Hauptsatz|Lemma|Lemme|Hilfssatz|Proposition|Proposizione|Corollary|Corollario|Corollaire|Korollar|Definition|Definizione|D[eé]finition|Conjecture|Congettura|Axiom|Assioma|Axiome|Claim|Remark|Remarks|Osservazione|Osservazioni|Remarque|Remarques|Bemerkung|Anmerkung|Example|Examples|Esempio|Esempi|Exemple|Exemples|Beispiel|Counterexample|Controesempio|Contre-exemple|Gegenbeispiel";

/// Standard keyword-first headers: `Theorem 3.2 (Riesz Representation).`, `Lemma 1.4.`, `Definition (Metric).`
fn statement_header_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        let pat = format!(
            r"(?im)(?:^|[.!?□∎]\s+|\n\s*)({STATEMENT_KEYWORDS_PATTERN})(?:\s+([A-Z]?\d+(?:[.\-]\d+)*[a-z]?|[IVXLCM]+|\*[A-Z0-9]*))?(?:\s*\(([^)\n]{{1,64}})\))?\s*(?:[.:—–-]|\n|$)"
        );
        Regex::new(&pat).unwrap()
    })
}

/// Prefix-numbered headers common in math books (Rudin, Lang, Hartshorne, Folland, Evans, etc.):
/// `3.2 Theorem.`, `3.2. Theorem (Hahn-Banach).`, `2.1.4 Lemma.`, `A.1 Definition:`, `(3.2) Proposition.`
fn prefix_numbered_header_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        let pat = format!(
            r"(?im)(?:^|[.!?□∎]\s+|\n\s*)(\(\d+(?:[.\-]\d+)*[a-z]?\)|(?:[A-Z]\.|[IVXLCM]+\.)\d+(?:[.\-]\d+)*[a-z]?\.?|\d+(?:[.\-]\d+)+[a-z]?\.?|\d+\.)\s+({STATEMENT_KEYWORDS_PATTERN})(?:\s*\(([^)\n]{{1,64}})\))?\s*(?:[.:—–-]|\n|$)"
        );
        Regex::new(&pat).unwrap()
    })
}

fn prose_ref_prefix_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        // Rejects back-references like "By Theorem 3.2", "see Lemma 1", "in Section 3.2 Theorem",
        // "in Proposition 2", "dal Teorema 1".
        Regex::new(
            r"(?i)\b(?:by|from|in|of|to|see|cf\.?|using|via|apply|applying|prove|proving|proved|proof\s+of|as\s+in|compare|recall|hence|then|since|with|under|section|sec\.?|chapter|ch\.?|subsection|part|appendix|page|p\.|pp\.|eq\.?|equation|fig\.?|figure|table|per|dal|dalla|del|della|nel|nella|vedi|v\.|cfr\.?|da|di|sezione|capitolo|paragrafo|par|d'apr[eè]s|selon|voir|dans|nach|aus|gem[aä][sß]|siehe|laut|wie\s+in|abschnitt|kapitel)\s+(?:the|a|an|il|lo|la|le|un|una|der|die|das|dem|den)?\s*$",
        )
        .unwrap()
    })
}

fn canonical_kind(keyword: &str) -> &'static str {
    let low = keyword.trim().to_ascii_lowercase();
    if low.starts_with("theo")
        || low.starts_with("théo")
        || low.starts_with("teor")
        || low == "satz"
        || low == "hauptsatz"
    {
        "theorem"
    } else if low.starts_with("lem") || low == "hilfssatz" {
        "lemma"
    } else if low.starts_with("prop") {
        "proposition"
    } else if low.starts_with("cor") || low.starts_with("kor") {
        "corollary"
    } else if low.starts_with("def") || low.starts_with("déf") {
        "definition"
    } else if low.starts_with("conj") || low.starts_with("cong") {
        "conjecture"
    } else if low.starts_with("ax") || low.starts_with("ass") {
        "axiom"
    } else if low.starts_with("rem")
        || low.starts_with("oss")
        || low.starts_with("bem")
        || low.starts_with("anm")
    {
        "remark"
    } else if low.starts_with("ex")
        || low.starts_with("esem")
        || low.starts_with("beisp")
        || low.starts_with("counter")
        || low.starts_with("contro")
        || low.starts_with("contre")
        || low.starts_with("gegen")
    {
        "example"
    } else {
        "claim"
    }
}

fn normalize_number_token(raw: &str) -> Option<String> {
    let stripped = raw
        .trim()
        .trim_start_matches('(')
        .trim_end_matches(')')
        .trim()
        .trim_end_matches('.')
        .trim();
    if stripped.is_empty() {
        None
    } else {
        Some(stripped.to_string())
    }
}

fn normalize_parenthetical_title(raw: &str) -> Option<String> {
    let collapsed = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed
        .trim()
        .trim_end_matches(['.', ':', ';', ','])
        .trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.chars().count() > 56 {
        let cut: String = trimmed.chars().take(55).collect();
        Some(format!("{cut}…"))
    } else {
        Some(trimmed.to_string())
    }
}

fn format_statement_label(kw: &str, num: Option<&str>, paren_title: Option<&str>) -> String {
    let mut label = String::new();
    let mut chars = kw.chars();
    if let Some(first) = chars.next() {
        for c in first.to_uppercase() {
            label.push(c);
        }
        label.push_str(&chars.as_str().to_lowercase());
    }
    if let Some(n) = num.and_then(normalize_number_token) {
        label.push(' ');
        label.push_str(&n);
    }
    if let Some(title) = paren_title.and_then(normalize_parenthetical_title) {
        label.push_str(" (");
        label.push_str(&title);
        label.push(')');
    }
    label
}

fn has_valid_preceding_context(text: &str, header_start: usize) -> bool {
    let prefix_start = header_start.saturating_sub(48);
    let mut safe_start = prefix_start;
    while safe_start < header_start && !text.is_char_boundary(safe_start) {
        safe_start += 1;
    }
    let prefix = &text[safe_start..header_start];
    let last_line_prefix = prefix.rsplit('\n').next().unwrap_or(prefix);
    if prose_ref_prefix_re().is_match(last_line_prefix) {
        return false;
    }

    // If the header appears mid-line right after text that didn't end a sentence, skip.
    let non_ws_before = last_line_prefix.trim_end();
    non_ws_before.is_empty()
        || non_ws_before.ends_with(['.', '!', '?', ')', ']', '□', '∎'])
}

fn is_toc_dot_leader(after: &str) -> bool {
    after.starts_with("...") || after.starts_with(". . .") || after.starts_with("···")
}

#[derive(Debug, Clone)]
struct CandidateHeader {
    header_start: usize,
    kw_start: usize,
    full_end: usize,
    kind: &'static str,
    label: String,
    is_prefix_style: bool,
    has_suffix_num: bool,
}

/// Detects **all** genuine mathematical statement headers inside `text` in reading order,
/// supporting both standard (`Theorem 3.2 (Riesz Representation).`) and prefix-numbered
/// textbook conventions (`3.2 Theorem.`, `2.1.4 Lemma.`, `1.1 Definition (Banach space).`).
pub fn detect_all_math_statements(text: &str) -> Vec<DetectedStatement> {
    if text.trim().len() < 12 {
        return Vec::new();
    }

    let mut by_kw_start: HashMap<usize, CandidateHeader> = HashMap::new();

    // Pass 1: standard keyword-first headers (`Theorem 3.2 (Riesz).`, `Lemma 1.4.`)
    for cap in statement_header_re().captures_iter(text) {
        let Some(kw_m) = cap.get(1) else {
            continue;
        };
        let kw = kw_m.as_str();
        let num = cap
            .get(2)
            .map(|m| m.as_str().trim())
            .filter(|s| !s.is_empty());
        let paren_title = cap
            .get(3)
            .map(|m| m.as_str().trim())
            .filter(|s| !s.is_empty());

        if !has_valid_preceding_context(text, kw_m.start()) {
            continue;
        }

        let full_end = cap.get(0).map(|m| m.end()).unwrap_or(kw_m.end());
        let after = text[full_end..].trim_start();
        if is_toc_dot_leader(after) {
            continue;
        }

        // Require either a number, a parenthetical attribution, or explicit body text after header.
        if num.is_none() && paren_title.is_none() && after.len() < 10 {
            continue;
        }

        let cand = CandidateHeader {
            header_start: kw_m.start(),
            kw_start: kw_m.start(),
            full_end,
            kind: canonical_kind(kw),
            label: format_statement_label(kw, num, paren_title),
            is_prefix_style: false,
            has_suffix_num: num.is_some(),
        };
        by_kw_start.insert(kw_m.start(), cand);
    }

    // Pass 2: prefix-numbered headers (`3.2 Theorem.`, `2.1.4 Lemma (Zorn).`, `(3.2) Proposition.`)
    for cap in prefix_numbered_header_re().captures_iter(text) {
        let (Some(num_m), Some(kw_m)) = (cap.get(1), cap.get(2)) else {
            continue;
        };
        let num_raw = num_m.as_str().trim();
        let kw = kw_m.as_str();
        let paren_title = cap
            .get(3)
            .map(|m| m.as_str().trim())
            .filter(|s| !s.is_empty());

        // Require capitalized keyword in prefix-numbered form (`3.2 Theorem.`, not prose `1.2 examples of`).
        if !kw.chars().next().is_some_and(|c| c.is_uppercase()) {
            continue;
        }

        // If the same keyword already matched with a suffix number (e.g. `3.2 Theorem 1.4.`),
        // keep the suffix-numbered match (`Theorem 1.4`) rather than misreading section `3.2`.
        if let Some(existing) = by_kw_start.get(&kw_m.start()) {
            if existing.has_suffix_num {
                continue;
            }
        }

        if !has_valid_preceding_context(text, num_m.start()) {
            continue;
        }

        let full_end = cap.get(0).map(|m| m.end()).unwrap_or(kw_m.end());
        let after = text[full_end..].trim_start();
        if is_toc_dot_leader(after) {
            continue;
        }

        let cand = CandidateHeader {
            header_start: num_m.start(),
            kw_start: kw_m.start(),
            full_end,
            kind: canonical_kind(kw),
            label: format_statement_label(kw, Some(num_raw), paren_title),
            is_prefix_style: true,
            has_suffix_num: false,
        };
        by_kw_start.insert(kw_m.start(), cand);
    }

    let mut ordered: Vec<CandidateHeader> = by_kw_start.into_values().collect();
    ordered.sort_by(|a, b| {
        a.header_start
            .cmp(&b.header_start)
            .then_with(|| b.is_prefix_style.cmp(&a.is_prefix_style))
            .then_with(|| a.kw_start.cmp(&b.kw_start))
    });

    let mut out = Vec::with_capacity(ordered.len());
    let mut last_end = 0usize;
    for cand in ordered {
        if cand.header_start < last_end {
            continue;
        }
        last_end = cand.full_end;
        out.push(DetectedStatement {
            kind: cand.kind,
            label: cand.label,
            byte_offset: cand.header_start,
        });
    }

    out
}

/// Detects the first genuine mathematical statement header (Theorem, Lemma, Proposition,
/// Corollary, Definition, Conjecture, Axiom, Claim, Remark, Example) in `text`.
pub fn detect_math_statement(text: &str) -> Option<DetectedStatement> {
    detect_all_math_statements(text).into_iter().next()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_multilingual_math_statement_headers_preserving_parenthetical_titles() {
        let thm = detect_math_statement(
            "Theorem 3.2 (Riesz Representation). Let H be a Hilbert space and let f be a bounded linear functional.",
        )
        .unwrap();
        assert_eq!(thm.kind, "theorem");
        assert_eq!(thm.label, "Theorem 3.2 (Riesz Representation)");

        let lem = detect_math_statement("Some intro sentence.\nLemma 1.4. Suppose X is compact.")
            .unwrap();
        assert_eq!(lem.kind, "lemma");
        assert_eq!(lem.label, "Lemma 1.4");

        let def_it =
            detect_math_statement("Definizione 2.1: Una varietà differenziabile è uno spazio...")
                .unwrap();
        assert_eq!(def_it.kind, "definition");
        assert_eq!(def_it.label, "Definizione 2.1");

        let satz = detect_math_statement("Satz 4. Ist G eine endliche Gruppe...").unwrap();
        assert_eq!(satz.kind, "theorem");
        assert_eq!(satz.label, "Satz 4");

        let rem = detect_math_statement("Osservazione 3.1. Il funzionale non è coercivo su L^1.")
            .unwrap();
        assert_eq!(rem.kind, "remark");
        assert_eq!(rem.label, "Osservazione 3.1");

        let ex = detect_math_statement("Counterexample 2.4. Take f(x) = x sin(1/x) on [0, 1].")
            .unwrap();
        assert_eq!(ex.kind, "example");
        assert_eq!(ex.label, "Counterexample 2.4");

        let unnumbered_named = detect_math_statement(
            "Lemma (Zorn's Lemma). Every nonempty partially ordered set in which every chain has an upper bound has a maximal element.",
        )
        .unwrap();
        assert_eq!(unnumbered_named.kind, "lemma");
        assert_eq!(unnumbered_named.label, "Lemma (Zorn's Lemma)");
    }

    #[test]
    fn detects_prefix_numbered_book_headers() {
        let t1 = detect_math_statement(
            "3.2 Theorem. Let X be a locally compact Hausdorff space.",
        )
        .unwrap();
        assert_eq!(t1.kind, "theorem");
        assert_eq!(t1.label, "Theorem 3.2");

        let l1 = detect_math_statement(
            "2.1.4 Lemma (Nakayama). Let M be a finitely generated A-module.",
        )
        .unwrap();
        assert_eq!(l1.kind, "lemma");
        assert_eq!(l1.label, "Lemma 2.1.4 (Nakayama)");

        let d1 = detect_math_statement(
            "Intro paragraph.\n1.1. Definition: A topological vector space is a vector space over K.",
        )
        .unwrap();
        assert_eq!(d1.kind, "definition");
        assert_eq!(d1.label, "Definition 1.1");

        let p1 = detect_math_statement(
            "(4.5) Proposition (Open Mapping). Every surjective bounded linear map is open.",
        )
        .unwrap();
        assert_eq!(p1.kind, "proposition");
        assert_eq!(p1.label, "Proposition 4.5 (Open Mapping)");

        let a1 = detect_math_statement(
            "A.2 Corollary. The dual space is complete.",
        )
        .unwrap();
        assert_eq!(a1.kind, "corollary");
        assert_eq!(a1.label, "Corollary A.2");
    }

    #[test]
    fn detects_multiple_statements_within_single_chunk() {
        let chunk = "\
Definition 1.1 (Compact Operator). A bounded linear operator T: X -> Y is compact if T(B) is precompact.
Remark 1.2. Every finite-rank operator is compact.
2.1.3 Lemma. The set of compact operators is a closed two-sided ideal. □
2.1.4 Theorem (Schauder). An operator T is compact if and only if its adjoint T* is compact.";

        let all = detect_all_math_statements(chunk);
        assert_eq!(all.len(), 4);
        assert_eq!(all[0].kind, "definition");
        assert_eq!(all[0].label, "Definition 1.1 (Compact Operator)");
        assert_eq!(all[1].kind, "remark");
        assert_eq!(all[1].label, "Remark 1.2");
        assert_eq!(all[2].kind, "lemma");
        assert_eq!(all[2].label, "Lemma 2.1.3");
        assert_eq!(all[3].kind, "theorem");
        assert_eq!(all[3].label, "Theorem 2.1.4 (Schauder)");

        // Byte offsets must point directly to each header inside the original chunk
        assert!(chunk[all[0].byte_offset..].starts_with("Definition 1.1"));
        assert!(chunk[all[1].byte_offset..].starts_with("Remark 1.2"));
        assert!(chunk[all[2].byte_offset..].starts_with("2.1.3 Lemma"));
        assert!(chunk[all[3].byte_offset..].starts_with("2.1.4 Theorem"));
    }

    #[test]
    fn rejects_prose_cross_references_and_toc_lines() {
        assert!(detect_math_statement(
            "By Theorem 3.2 we immediately deduce that the operator is compact."
        )
        .is_none());
        assert!(detect_math_statement(
            "For the proof, see Lemma 1.4 and apply Proposition 2.1 to the boundary."
        )
        .is_none());
        assert!(detect_math_statement(
            "Dal Teorema 3 segue che la serie converge uniformemente."
        )
        .is_none());
        assert!(detect_math_statement("Theorem 3.2 ........... 45").is_none());
        assert!(detect_math_statement(
            "In Section 3.2 Theorem is discussed informally without proof."
        )
        .is_none());
        assert!(detect_math_statement("We give 2.1 examples of compact manifolds.").is_none());
    }
}
