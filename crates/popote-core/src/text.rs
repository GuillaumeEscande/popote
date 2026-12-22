//! Text helpers: normalization for matching, slugs.

use unicode_normalization::UnicodeNormalization;

/// Lowercase, strip diacritics, expand ligatures, collapse whitespace.
/// Used as the key for ingredient aliases and title deduplication.
pub fn normalize(input: &str) -> String {
    let expanded = input
        .replace(['œ', 'Œ'], "oe")
        .replace(['æ', 'Æ'], "ae")
        .replace(['’', '‘', '`'], "'");
    let stripped: String = expanded
        .nfd()
        .filter(|c| !unicode_normalization::char::is_combining_mark(*c))
        .collect::<String>()
        .to_lowercase();
    stripped.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// URL/identifier-safe slug: `Œufs brouillés` → `oeufs-brouilles`.
pub fn slugify(input: &str) -> String {
    let norm = normalize(input);
    let mut out = String::with_capacity(norm.len());
    let mut dash = false;
    for c in norm.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.len() > 80 {
        out.truncate(80);
        while out.ends_with('-') {
            out.pop();
        }
    }
    out
}

/// Conservative French singularization used for lookup keys only
/// (`oeufs` → `oeuf`, `poireaux` → `poireau`), never for identifiers.
/// Words ending in -s that are singular (`ananas`, `frais`, `pastis`, `jus`,
/// `pois`) and words in -x (`noix`, `roux`) are left untouched.
pub fn singularize_fr(word: &str) -> String {
    let w = word.trim();
    if w.chars().count() <= 3 {
        return w.to_string();
    }
    if let Some(stem) = w.strip_suffix("eaux") {
        return format!("{stem}eau");
    }
    if let Some(stem) = w.strip_suffix('s')
        && !["s", "i", "u", "a", "o"].iter().any(|e| stem.ends_with(e))
    {
        return stem.to_string();
    }
    w.to_string()
}

/// Preparation words that do not change what you buy.
const PREPARATION_SUFFIXES: &[&str] = &[
    "en poudre",
    "extra vierge",
    "extra-vierge",
    "hache",
    "hachee",
    "haches",
    "hachees",
    "fondu",
    "fondue",
    "fondus",
    "frais",
    "rape",
    "rapee",
    "rapes",
    "rapees",
    "moulu",
    "moulue",
    "concasse",
    "concassee",
    "concasses",
    "emince",
    "eminces",
    "emincee",
    "cisele",
    "ciselee",
    "tamise",
    "tamisee",
    "pele",
    "pelee",
    "peles",
    "pelees",
    "epluche",
    "epluchee",
    "entier",
    "entiere",
    "entiers",
    "entieres",
    "ramolli",
    "pommade",
    "tiede",
    "froid",
    "froide",
    "bien mur",
    "bien mure",
    "mur",
    "mure",
    "de bonne qualite",
    "bio",
];

/// Product names that look like "ingredient + preparation word".
const PRODUCTS: &[&str] = &["fromage frais", "pate fraiche", "pates fraiches"];

/// Lookup key of an ingredient name: normalized, parentheses and figures
/// removed, trailing preparation words removed (`Persil haché` → `persil`,
/// `chocolat noir 72 %` → `chocolat noir`).
pub fn ingredient_key(name: &str) -> String {
    let mut s = normalize(name);
    // Drop parenthetical remarks.
    while let (Some(a), Some(b)) = (s.find('('), s.find(')')) {
        if b < a {
            break;
        }
        s.replace_range(a..=b, " ");
    }
    // Drop figures and percentages.
    let s: String = s
        .split_whitespace()
        .filter(|w| !w.chars().any(|c| c.is_ascii_digit()) && *w != "%")
        .collect::<Vec<_>>()
        .join(" ");
    let mut s = s
        .trim_matches(|c: char| c == ',' || c == '.' || c == ' ')
        .to_string();
    loop {
        let before = s.clone();
        if PRODUCTS.contains(&s.as_str()) {
            break;
        }
        for suffix in PREPARATION_SUFFIXES {
            if let Some(stem) = s.strip_suffix(suffix) {
                let stem = stem.trim_end();
                if !stem.is_empty() && stem.len() < s.len() {
                    s = stem.to_string();
                }
            }
        }
        if s == before {
            break;
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes() {
        assert_eq!(normalize("  Œufs   Brouillés "), "oeufs brouilles");
        assert_eq!(normalize("Crème fraîche"), "creme fraiche");
    }

    #[test]
    fn slugs() {
        assert_eq!(
            slugify("Tarte amandine aux cassis !"),
            "tarte-amandine-aux-cassis"
        );
        assert_eq!(slugify("Pâte à crêpes"), "pate-a-crepes");
    }

    #[test]
    fn singular() {
        assert_eq!(singularize_fr("oeufs"), "oeuf");
        assert_eq!(singularize_fr("poireaux"), "poireau");
        assert_eq!(singularize_fr("riz"), "riz");
        assert_eq!(singularize_fr("ananas"), "ananas");
        assert_eq!(singularize_fr("frais"), "frais");
        assert_eq!(singularize_fr("noix"), "noix");
        assert_eq!(singularize_fr("epinards"), "epinard");
    }

    #[test]
    fn ingredient_keys() {
        assert_eq!(ingredient_key("Persil haché"), "persil");
        assert_eq!(ingredient_key("chocolat noir 72 %"), "chocolat noir");
        assert_eq!(
            ingredient_key("huile d'olive extra vierge"),
            "huile d'olive"
        );
        assert_eq!(ingredient_key("cannelle en poudre"), "cannelle");
        assert_eq!(ingredient_key("thym frais"), "thym");
        assert_eq!(ingredient_key("beurre (doux)"), "beurre");
        assert_eq!(ingredient_key("crème fraîche"), "creme fraiche");
        assert_eq!(ingredient_key("fromage frais"), "fromage frais");
        assert_eq!(ingredient_key("frais"), "frais");
    }
}
