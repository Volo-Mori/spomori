use std::collections::HashSet;

use unicode_normalization::UnicodeNormalization;

pub const VARIANT_TOKENS: &[&str] = &[
    "live",
    "remix",
    "cover",
    "karaoke",
    "instrumental",
    "acoustic",
    "sped",
    "slowed",
    "reverb",
    "nightcore",
    "8d",
    "extended",
    "mashup",
    "tribute",
    "parody",
    "edit",
];

pub fn normalize_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut prev_space = true;
    for ch in input.nfkc() {
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
            prev_space = false;
        } else if !prev_space {
            out.push(' ');
            prev_space = true;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

/// Strips noisy trailing feat./remaster/version decorators for cleaner YouTube Music queries.
pub fn clean_title_for_search(title: &str) -> String {
    let mut s = title.to_string();
    for sep in [" - ", " (feat.", " (ft.", " [feat.", " (Remaster", " - Remaster"] {
        if let Some(pos) = s.to_lowercase().find(&sep.to_lowercase()) {
            // Keep meaningful variants like Live / Remix / Acoustic
            let tail = s[pos..].to_lowercase();
            let keeps_variant = ["live", "remix", "acoustic", "instrumental", "slowed", "sped"]
                .iter()
                .any(|v| tail.contains(v));
            if !keeps_variant {
                s.truncate(pos);
            }
        }
    }
    s.trim().to_string()
}

pub fn token_set(input: &str) -> HashSet<String> {
    normalize_text(input)
        .split_whitespace()
        .filter(|t| t.len() > 1 || t.chars().all(|c| c.is_ascii_digit()))
        .map(str::to_string)
        .collect()
}

pub fn jaccard_similarity(a: &str, b: &str) -> f32 {
    let ta = token_set(a);
    let tb = token_set(b);
    if ta.is_empty() && tb.is_empty() {
        return 1.0;
    }
    if ta.is_empty() || tb.is_empty() {
        return 0.0;
    }
    let inter = ta.intersection(&tb).count() as f32;
    let union = ta.union(&tb).count() as f32;
    inter / union
}

/// Returns a negative penalty if candidate introduces or drops variant keywords
/// (live, remix, cover, sped up, slowed, karaoke, instrumental, etc.) relative to the source title.
pub fn variant_mismatch_penalty(source_title: &str, source_album: &str, candidate_title: &str) -> f32 {
    let src_combined = format!("{} {}", source_title, source_album);
    let src_tokens = token_set(&src_combined);
    let cand_tokens = token_set(candidate_title);

    for &tok in VARIANT_TOKENS {
        let in_src = src_tokens.contains(tok);
        let in_cand = cand_tokens.contains(tok);
        if in_cand && !in_src {
            // Special allowance: "edit" inside radio edit only penalized if >4s off (handled by caller too)
            return -0.50;
        }
        if in_src && !in_cand && (tok == "live" || tok == "remix" || tok == "acoustic" || tok == "instrumental") {
            return -0.35;
        }
    }
    0.0
}

/// Simple normalized Levenshtein similarity in [0.0, 1.0].
pub fn levenshtein_similarity(a: &str, b: &str) -> f32 {
    let na = normalize_text(a);
    let nb = normalize_text(b);
    if na == nb {
        return 1.0;
    }
    let ca: Vec<char> = na.chars().collect();
    let cb: Vec<char> = nb.chars().collect();
    if ca.is_empty() || cb.is_empty() {
        return 0.0;
    }
    let max_len = ca.len().max(cb.len()) as f32;
    let mut prev: Vec<usize> = (0..=cb.len()).collect();
    let mut curr = vec![0usize; cb.len() + 1];
    for (i, ch_a) in ca.iter().enumerate() {
        curr[0] = i + 1;
        for (j, ch_b) in cb.iter().enumerate() {
            let cost = usize::from(ch_a != ch_b);
            curr[j + 1] = (prev[j + 1] + 1).min(curr[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    (1.0 - (prev[cb.len()] as f32 / max_len)).clamp(0.0, 1.0)
}
