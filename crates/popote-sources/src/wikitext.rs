//! Just enough MediaWiki wikitext handling to extract recipes: templates,
//! links, categories, headings and lists.

use popote_core::text::normalize;

/// Templates whose last positional parameter is the visible text
/// (`{{i|'=oui|emmental}}` → `emmental`, `{{Ustensile|poêle}}` → `poêle`).
const TEXT_TEMPLATES: &[&str] = &[
    "ing",
    "zutat",
    "i",
    "ingredient",
    "ingrédient",
    "ustensile",
    "lien",
    "w",
    "nobr",
    "temp",
    "°c",
];

#[derive(Debug, Default, Clone)]
pub struct CleanPage {
    pub categories: Vec<String>,
    /// (heading level, heading, lines below it). Level 0 = before any heading.
    pub sections: Vec<Section>,
}

#[derive(Debug, Default, Clone)]
pub struct Section {
    pub level: usize,
    pub heading: String,
    pub lines: Vec<String>,
}

pub fn parse(wikitext: &str) -> CleanPage {
    let mut categories = Vec::new();
    let without_comments = remove_between(wikitext, "<!--", "-->");
    let without_refs = remove_ref_tags(&without_comments);
    let expanded = expand_templates(&without_refs);
    let linked = expand_links(&expanded, &mut categories);

    let mut sections = vec![Section::default()];
    for raw_line in linked.lines() {
        let line = clean_inline(raw_line);
        if line.trim().is_empty() || line.trim() == "----" {
            continue;
        }
        if let Some((level, heading)) = heading(&line) {
            sections.push(Section {
                level,
                heading,
                lines: vec![],
            });
        } else {
            sections.last_mut().expect("non-empty").lines.push(line);
        }
    }
    CleanPage {
        categories,
        sections,
    }
}

fn heading(line: &str) -> Option<(usize, String)> {
    let t = line.trim();
    if !t.starts_with('=') || !t.ends_with('=') {
        return None;
    }
    let level = t.chars().take_while(|c| *c == '=').count();
    let inner = t.trim_matches('=').trim();
    (!inner.is_empty()).then(|| (level, inner.to_string()))
}

/// `* item` / `# step` → (marker, text).
pub fn list_item(line: &str) -> Option<(char, String)> {
    let t = line.trim_start();
    let marker = t.chars().next()?;
    if !matches!(marker, '*' | '#') {
        return None;
    }
    let text = t.trim_start_matches(['*', '#', ':', ';']).trim();
    (!text.is_empty()).then(|| (marker, text.to_string()))
}

/// Section titles announcing ingredients, in the languages we read
/// (compared after `normalize`: lowercase, no accents).
const INGREDIENT_WORDS: &[&str] = &[
    "ingredient",
    "zutat",
    "ingredienti",
    "ingredientes",
    "skladnik",
    "składnik",
    "ingrediënt",
];

/// Section titles announcing the method.
const STEP_WORDS: &[&str] = &[
    // fr
    "preparation",
    "realisation",
    "recette",
    "etape",
    "instruction",
    "methode",
    "procede",
    "cuisson",
    "deroulement",
    // en
    "procedure",
    "direction",
    "method",
    "steps",
    // de
    "zubereitung",
    "anleitung",
    // it
    "preparazione",
    "procedimento",
    "esecuzione",
    // es / pt
    "preparacion",
    "procedimiento",
    "elaboracion",
    "modo de preparo",
    "preparo",
    "metodo",
    // pl
    "przygotowanie",
    "wykonanie",
];

pub fn is_ingredient_heading(h: &str) -> bool {
    let n = normalize(h);
    INGREDIENT_WORDS.iter().any(|k| n.contains(k))
}

pub fn is_steps_heading(h: &str) -> bool {
    let n = normalize(h);
    STEP_WORDS.iter().any(|k| n.contains(k))
}

/// Parameters of the top-level templates of a page, in order:
/// `{{Recipe summary|Servings=4|Time=1 h}}` → ("recipe summary", [("servings","4"), …]).
/// Keys are normalized; values keep their wikitext.
pub fn top_level_templates(wikitext: &str) -> Vec<(String, Vec<(String, String)>)> {
    let mut out = Vec::new();
    let b = wikitext.as_bytes();
    let mut i = 0;
    while i + 1 < b.len() {
        if b[i] == b'{' && b[i + 1] == b'{' {
            // Find the matching "}}" with nesting.
            let mut depth = 0;
            let mut j = i;
            while j + 1 < b.len() {
                if b[j] == b'{' && b[j + 1] == b'{' {
                    depth += 1;
                    j += 2;
                } else if b[j] == b'}' && b[j + 1] == b'}' {
                    depth -= 1;
                    j += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    j += 1;
                }
            }
            if depth != 0 {
                break;
            }
            let inner = &wikitext[i + 2..j - 2];
            let parts = split_top_level(inner);
            let name = normalize(parts.first().map(|s| s.trim()).unwrap_or_default())
                .trim_start_matches(':')
                .to_string();
            let params = parts
                .iter()
                .skip(1)
                .filter_map(|p| {
                    let (k, v) = p.split_once('=')?;
                    Some((normalize(k.trim()), v.trim().to_string()))
                })
                .collect();
            out.push((name, params));
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

/// Split on `|` outside nested `{{…}}` and `[[…]]`.
fn split_top_level(s: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    let (mut braces, mut brackets) = (0i32, 0i32);
    let chars: Vec<char> = s.chars().collect();
    let mut k = 0;
    while k < chars.len() {
        let c = chars[k];
        let next = chars.get(k + 1).copied();
        match (c, next) {
            ('{', Some('{')) => {
                braces += 1;
                parts.last_mut().unwrap().push_str("{{");
                k += 2;
                continue;
            }
            ('}', Some('}')) => {
                braces -= 1;
                parts.last_mut().unwrap().push_str("}}");
                k += 2;
                continue;
            }
            ('[', Some('[')) => {
                brackets += 1;
                parts.last_mut().unwrap().push_str("[[");
                k += 2;
                continue;
            }
            (']', Some(']')) => {
                brackets -= 1;
                parts.last_mut().unwrap().push_str("]]");
                k += 2;
                continue;
            }
            ('|', _) if braces == 0 && brackets == 0 => parts.push(String::new()),
            _ => parts.last_mut().unwrap().push(c),
        }
        k += 1;
    }
    parts
}

/// First template parameter whose (normalized) key is in `keys`.
pub fn param<'a>(
    templates: &'a [(String, Vec<(String, String)>)],
    keys: &[&str],
) -> Option<&'a str> {
    templates
        .iter()
        .flat_map(|(_, params)| params.iter())
        .find(|(k, v)| keys.contains(&k.as_str()) && !v.trim().is_empty())
        .map(|(_, v)| v.as_str())
}

pub const SERVINGS_KEYS: &[&str] = &[
    "servings",
    "serves",
    "yield",
    "portions",
    "personnes",
    "comensales",
    "raciones",
    "porciones",
    "portionen",
    "personen",
    "porzioni",
    "persone",
    "porcoes",
    "porcje",
    "osoby",
];
pub const TIME_KEYS: &[&str] = &[
    "time",
    "total time",
    "tiempo",
    "zeit",
    "tempo",
    "czas",
    "duree",
    "temps",
];
pub const DIFFICULTY_KEYS: &[&str] = &[
    "difficulty",
    "dificultad",
    "schwierigkeit",
    "difficolta",
    "dificuldade",
    "trudnosc",
    "difficulte",
];
pub const TEMPLATE_INGREDIENT_KEYS: &[&str] = &[
    "ingredients",
    "ingredientes",
    "zutaten",
    "ingredienti",
    "skladniki",
    "składniki",
];
pub const TEMPLATE_STEP_KEYS: &[&str] = &[
    "procedimiento",
    "preparacion",
    "procedure",
    "directions",
    "method",
    "zubereitung",
    "preparazione",
    "procedimento",
    "preparo",
    "modo de preparo",
    "przygotowanie",
    "preparation",
];

fn remove_between(s: &str, open: &str, close: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find(open) {
        out.push_str(&rest[..i]);
        match rest[i..].find(close) {
            Some(j) => rest = &rest[i + j + close.len()..],
            None => {
                rest = "";
                break;
            }
        }
    }
    out.push_str(rest);
    out
}

fn remove_ref_tags(s: &str) -> String {
    let mut out = remove_between(s, "<ref>", "</ref>");
    // <ref name="x">…</ref> and <ref name="x" />
    while let Some(i) = out.find("<ref") {
        let tail = &out[i..];
        let end = if let Some(j) = tail.find("/>").filter(|j| tail[..*j].find('>').is_none()) {
            i + j + 2
        } else if let Some(j) = tail.find("</ref>") {
            i + j + 6
        } else {
            out.len()
        };
        out.replace_range(i..end, "");
    }
    out
}

/// Expand (or drop) `{{…}}` templates, innermost first.
fn expand_templates(s: &str) -> String {
    let mut text = s.to_string();
    for _ in 0..20 {
        // Find an innermost template: "{{" followed by "}}" with no "{{" between.
        let Some(start) = innermost_template(&text) else {
            break;
        };
        let end = text[start..]
            .find("}}")
            .map(|j| start + j)
            .expect("checked");
        let inner = &text[start + 2..end];
        let replacement = render_template(inner);
        text.replace_range(start..end + 2, &replacement);
    }
    text
}

fn innermost_template(s: &str) -> Option<usize> {
    let mut last_open = None;
    let bytes = s.as_bytes();
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i] == b'{' && bytes[i + 1] == b'{' {
            last_open = Some(i);
            i += 2;
            continue;
        }
        if bytes[i] == b'}' && bytes[i + 1] == b'}' && last_open.is_some() {
            return last_open;
        }
        i += 1;
    }
    None
}

fn render_template(inner: &str) -> String {
    let mut parts = inner.split('|');
    let name = normalize(parts.next().unwrap_or_default().trim());
    if TEXT_TEMPLATES.contains(&name.as_str()) {
        parts
            .rfind(|p| !p.contains('='))
            .map(|p| p.trim().to_string())
            .unwrap_or_default()
    } else {
        String::new()
    }
}

/// `[[a|b]]` → b, `[[a]]` → a, files dropped, categories collected.
fn expand_links(s: &str, categories: &mut Vec<String>) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find("[[") {
        out.push_str(&rest[..i]);
        // Matching "]]" with nesting (file captions can contain links).
        let tail = &rest[i + 2..];
        let mut depth = 1;
        let mut j = 0;
        let b = tail.as_bytes();
        while j + 1 < b.len() {
            if b[j] == b'[' && b[j + 1] == b'[' {
                depth += 1;
                j += 2;
            } else if b[j] == b']' && b[j + 1] == b']' {
                depth -= 1;
                if depth == 0 {
                    break;
                }
                j += 2;
            } else {
                j += 1;
            }
        }
        if depth != 0 {
            rest = tail;
            continue;
        }
        let inner = &tail[..j];
        rest = &tail[j + 2..];
        let (target, label) = match inner.split_once('|') {
            Some((t, l)) => (t.trim(), Some(l.trim())),
            None => (inner.trim(), None),
        };
        let lower = target.to_lowercase();
        if let Some(cat) = lower
            .strip_prefix("catégorie:")
            .or_else(|| lower.strip_prefix("category:"))
        {
            let _ = cat;
            let name = target
                .split_once(':')
                .map(|x| x.1)
                .unwrap_or_default()
                .trim();
            categories.push(name.to_string());
            continue;
        }
        if ["fichier:", "file:", "image:", "media:"]
            .iter()
            .any(|p| lower.starts_with(p))
        {
            continue;
        }
        let shown = label.unwrap_or_else(|| target.rsplit('/').next().unwrap_or(target));
        out.push_str(shown);
    }
    out.push_str(rest);
    out
}

fn clean_inline(line: &str) -> String {
    let mut s = line.replace("'''", "").replace("''", "");
    // External links: [http://x label] → label
    while let Some(i) = s.find("[http") {
        let Some(j) = s[i..].find(']') else { break };
        let inner = &s[i + 1..i + j];
        let label = inner.split_once(' ').map(|x| x.1).unwrap_or("").to_string();
        s.replace_range(i..i + j + 1, &label);
    }
    // HTML tags
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&nbsp;", " ")
        .replace("__NOTOC__", "")
        .replace("__TOC__", "")
}

#[cfg(test)]
mod tests {
    use super::*;

    const CROQUE: &str = r#"{{livre de cuisine}}

== Ingrédients de base ==
[[Fichier:Sandwich-Mixto.jpg|vignette|Croque-monsieur servi dans une [[assiette]]]]
* {{i|pain de mie}} (2 tranches par croque-monsieur),
* {{i|'=oui|emmental}} en tranches,
* [[gruyère]] râpé (1 petit sachet).<ref name="a">Note</ref>

== Préparation avec un four ==
# Préchauffer le four 10 minutes à [[Thermostat de cuisson|210 °C]].
# Cuire au {{Ustensile|four}}.
----
[[Catégorie:Cuisine française|{{SUBPAGENAME}}|Croque-monsieur]]
"#;

    #[test]
    fn reads_template_params() {
        let text = "{{Artes culinarias/Datos de receta\n|comensales = 10\n|tiempo = 35 (min)\n|ingredientes =\n* 4 {{ing|huevo}}s\n* [[azúcar|Azúcar]]\n|procedimiento =\n# Mezclar.\n}}";
        let t = top_level_templates(text);
        assert_eq!(t.len(), 1);
        assert_eq!(param(&t, SERVINGS_KEYS), Some("10"));
        assert_eq!(param(&t, TIME_KEYS), Some("35 (min)"));
        let ing = param(&t, TEMPLATE_INGREDIENT_KEYS).unwrap();
        let page = parse(ing);
        let items: Vec<String> = page.sections[0]
            .lines
            .iter()
            .filter_map(|l| list_item(l))
            .map(|x| x.1)
            .collect();
        assert_eq!(items, vec!["4 huevos", "Azúcar"]);
        assert!(is_ingredient_heading("Składniki"));
        assert!(is_steps_heading("Zubereitung"));
    }

    #[test]
    fn parses_recipe_page() {
        let page = parse(CROQUE);
        assert_eq!(page.categories, vec!["Cuisine française"]);
        let ing = page
            .sections
            .iter()
            .find(|s| is_ingredient_heading(&s.heading))
            .unwrap();
        let items: Vec<String> = ing
            .lines
            .iter()
            .filter_map(|l| list_item(l))
            .map(|x| x.1)
            .collect();
        assert_eq!(items[0], "pain de mie (2 tranches par croque-monsieur),");
        assert_eq!(items[1], "emmental en tranches,");
        assert_eq!(items[2], "gruyère râpé (1 petit sachet).");
        let steps = page
            .sections
            .iter()
            .find(|s| is_steps_heading(&s.heading))
            .unwrap();
        let st: Vec<String> = steps
            .lines
            .iter()
            .filter_map(|l| list_item(l))
            .map(|x| x.1)
            .collect();
        assert_eq!(st[0], "Préchauffer le four 10 minutes à 210 °C.");
        assert_eq!(st[1], "Cuire au four.");
    }
}
