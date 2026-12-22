//! Cooklang generation and validation.
//!
//! The LLM never writes Cooklang: it returns a [`StructuredRecipe`] whose
//! steps reference ingredients by id (`{i1}`). This module checks that JSON
//! semantically, renders it to Cooklang and reparses the result with the
//! official `cooklang` crate. A recipe is therefore valid by construction.

use std::collections::{BTreeSet, HashMap};
use std::sync::OnceLock;

use cooklang::CooklangParser;

use crate::contracts::{Provenance, StructuredIngredient, StructuredRecipe};

/// Semantic checks on the LLM output. Returns the list of problems, written
/// so that they can be sent back to the LLM as-is.
pub fn validate(recipe: &StructuredRecipe) -> Vec<String> {
    let mut errors = Vec::new();
    if !recipe.est_une_recette {
        return errors;
    }
    if recipe.titre.trim().is_empty() {
        errors.push("`titre` est vide.".into());
    }
    if recipe.ingredients.is_empty() {
        errors.push("La recette n'a aucun ingrédient.".into());
    }
    if recipe.etapes.is_empty() {
        errors.push("La recette n'a aucune étape.".into());
    }
    if let Some(p) = recipe.portions
        && (p == 0 || p > 500)
    {
        errors.push(format!("`portions` = {p} n'est pas plausible."));
    }

    let mut ids = BTreeSet::new();
    for ing in &recipe.ingredients {
        if ing.id.trim().is_empty() {
            errors.push(format!("L'ingrédient « {} » n'a pas d'id.", ing.texte));
        } else if !ids.insert(ing.id.as_str()) {
            errors.push(format!(
                "L'id d'ingrédient `{}` est utilisé deux fois.",
                ing.id
            ));
        }
        if ing.canonique.trim().is_empty() {
            errors.push(format!(
                "L'ingrédient `{}` n'a pas de nom canonique.",
                ing.id
            ));
        }
        if let Some(q) = ing.quantite
            && (!q.is_finite() || q <= 0.0)
        {
            errors.push(format!(
                "La quantité de `{}` doit être positive ou null (reçu {q}).",
                ing.id
            ));
        }
    }

    let mut used = BTreeSet::new();
    for (n, step) in recipe.etapes.iter().enumerate() {
        if step.texte.trim().is_empty() {
            errors.push(format!("L'étape {} est vide.", n + 1));
        }
        for r in references(&step.texte) {
            if !ids.contains(r.as_str()) {
                errors.push(format!(
                    "L'étape {} référence {{{r}}} qui n'existe pas dans `ingredients`.",
                    n + 1
                ));
            }
            used.insert(r);
        }
    }
    for id in &ids {
        if !used.contains(*id) {
            errors.push(format!(
                "L'ingrédient `{id}` n'est référencé dans aucune étape : ajoute {{{id}}} dans l'étape où il est utilisé."
            ));
        }
    }
    errors
}

/// Deterministic fixes applied to the LLM output before validation, so that
/// small omissions do not cost a full LLM round-trip:
/// 1. references to unknown ids are unwrapped (`{i9}` → removed);
/// 2. an unreferenced ingredient whose name appears in a step is linked there;
/// 3. if a few (≤ 1/3) remain unreferenced, a "mise en place" step lists them.
///
/// Returns the number of fixes applied.
/// Deterministic fixes on the raw LLM JSON before it is checked against the
/// schema, for shapes the model keeps producing despite the prompt:
/// steps as plain strings, `text`/`instruction` instead of `texte`, an
/// ingredient without `texte` or `canonique`, `null` items, a missing or
/// unknown `difficulte`/`type_plat`, numbers written as strings. Returns the
/// number of fixes.
pub fn repair_json(v: &mut serde_json::Value) -> usize {
    use serde_json::{Value, json};
    let Some(obj) = v.as_object_mut() else {
        return 0;
    };
    let mut fixes = 0;
    if obj.get("est_une_recette").and_then(Value::as_bool) == Some(false) {
        return 0;
    }
    let rename = |o: &mut serde_json::Map<String, Value>, to: &str, from: &[&str]| -> bool {
        if o.get(to).is_some_and(|x| !x.is_null()) {
            return false;
        }
        for f in from {
            if let Some(x) = o.remove(*f).filter(|x| !x.is_null()) {
                o.insert(to.to_string(), x);
                return true;
            }
        }
        false
    };
    if let Some(Value::Array(steps)) = obj.get_mut("etapes") {
        let before = steps.len();
        steps.retain(|s| !s.is_null());
        fixes += before - steps.len();
        for s in steps.iter_mut() {
            match s {
                Value::String(t) => {
                    *s = json!({ "texte": t.clone() });
                    fixes += 1;
                }
                Value::Object(o) => {
                    if rename(o, "texte", &["text", "instruction", "description", "etape", "contenu"]) {
                        fixes += 1;
                    }
                    if o.get("minuteur_min").is_some_and(Value::is_string) {
                        let n = o["minuteur_min"].as_str().and_then(|t| t.trim().replace(',', ".").parse::<f64>().ok());
                        o.insert("minuteur_min".into(), n.map_or(Value::Null, |n| json!(n)));
                        fixes += 1;
                    }
                }
                _ => {}
            }
        }
    }
    if let Some(Value::Array(ings)) = obj.get_mut("ingredients") {
        let before = ings.len();
        ings.retain(|s| !s.is_null());
        fixes += before - ings.len();
        for (n, ing) in ings.iter_mut().enumerate() {
            let Value::Object(o) = ing else { continue };
            if rename(o, "texte", &["nom", "name", "text"]) {
                fixes += 1;
            }
            for (to, from) in [("texte", "canonique"), ("canonique", "texte")] {
                if o.get(to).is_none_or(Value::is_null)
                    && let Some(x) = o.get(from).filter(|x| x.is_string()).cloned()
                {
                    o.insert(to.into(), x);
                    fixes += 1;
                }
            }
            if o.get("id").is_none_or(|x| !x.is_string()) {
                o.insert("id".into(), json!(format!("i{}", n + 1)));
                fixes += 1;
            }
            if o.get("quantite").is_some_and(Value::is_string) {
                let q = o["quantite"].as_str().and_then(|t| t.trim().replace(',', ".").parse::<f64>().ok());
                o.insert("quantite".into(), q.map_or(Value::Null, |q| json!(q)));
                fixes += 1;
            }
        }
    }
    for (key, allowed, default) in [
        ("difficulte", &["facile", "moyen", "difficile"][..], "moyen"),
        (
            "type_plat",
            &["entree", "plat", "accompagnement", "dessert", "gouter", "boisson", "sauce", "autre"][..],
            "autre",
        ),
    ] {
        let norm = obj
            .get(key)
            .and_then(Value::as_str)
            .map(|t| crate::text::normalize(t).replace([' ', '-'], "_"));
        if !norm.as_deref().is_some_and(|n| allowed.contains(&n)) {
            obj.insert(key.into(), json!(default));
            fixes += 1;
        } else if norm.as_deref() != obj.get(key).and_then(Value::as_str) {
            obj.insert(key.into(), json!(norm.unwrap()));
            fixes += 1;
        }
    }
    for key in ["description", "raison_rejet", "portions", "temps_preparation_min", "temps_cuisson_min"] {
        if obj.get(key).is_some_and(Value::is_null) {
            obj.remove(key);
        }
    }
    for key in ["portions", "temps_preparation_min", "temps_cuisson_min"] {
        if let Some(t) = obj.get(key).and_then(Value::as_str) {
            let n = t.trim().split(|c: char| !c.is_ascii_digit()).next().and_then(|d| d.parse::<u32>().ok());
            match n {
                Some(n) => obj.insert(key.into(), json!(n)),
                None => obj.remove(key),
            };
            fixes += 1;
        }
    }
    if obj.get("tags").is_some_and(|t| !t.is_array()) {
        obj.insert("tags".into(), json!([]));
        fixes += 1;
    }
    fixes
}

pub fn repair(recipe: &mut StructuredRecipe) -> usize {
    if !recipe.est_une_recette || recipe.etapes.is_empty() {
        return 0;
    }
    let mut fixes = 0;
    // "unité", "pièce"… are not units: a count of items has no unit.
    for ing in &mut recipe.ingredients {
        let piece = ing.unite.as_deref().map(|u| {
            let u = crate::text::normalize(u);
            [
                "unite", "unites", "piece", "pieces", "pc", "pcs", "unit", "units", "x", "",
            ]
            .contains(&u.trim())
        });
        if piece == Some(true) {
            ing.unite = None;
            fixes += 1;
        }
    }
    let ids: BTreeSet<String> = recipe.ingredients.iter().map(|i| i.id.clone()).collect();

    for step in &mut recipe.etapes {
        for r in references(&step.texte) {
            if !ids.contains(&r) {
                step.texte = step.texte.replace(&format!("{{{r}}}"), "");
                fixes += 1;
            }
        }
    }

    let referenced = |recipe: &StructuredRecipe| -> BTreeSet<String> {
        recipe
            .etapes
            .iter()
            .flat_map(|s| references(&s.texte))
            .collect()
    };
    let used = referenced(recipe);
    let missing: Vec<(String, Vec<String>)> = recipe
        .ingredients
        .iter()
        .filter(|i| !used.contains(&i.id))
        .map(|i| (i.id.clone(), vec![i.texte.clone(), i.canonique.clone()]))
        .collect();
    for (id, names) in &missing {
        'names: for name in names {
            let name = name.trim();
            if name.chars().count() < 3 {
                continue;
            }
            for step in &mut recipe.etapes {
                if let Some(pos) = find_word(&step.texte, name) {
                    step.texte
                        .replace_range(pos..pos + name.len(), &format!("{{{id}}}"));
                    fixes += 1;
                    break 'names;
                }
            }
        }
    }

    let used = referenced(recipe);
    let still: Vec<String> = recipe
        .ingredients
        .iter()
        .filter(|i| !used.contains(&i.id))
        .map(|i| format!("{{{}}}", i.id))
        .collect();
    if !still.is_empty() && still.len() * 3 <= recipe.ingredients.len().max(3) {
        let list = match still.len() {
            1 => still[0].clone(),
            n => format!("{} et {}", still[..n - 1].join(", "), still[n - 1]),
        };
        recipe.etapes.insert(
            0,
            crate::contracts::StructuredStep {
                texte: format!("Préparer {list}."),
                minuteur_min: None,
            },
        );
        fixes += still.len();
    }
    fixes
}

/// Case-insensitive search of `needle` as a whole word, outside `{…}`.
/// Returns a byte offset valid in `haystack`.
fn find_word(haystack: &str, needle: &str) -> Option<usize> {
    let hay = haystack.to_lowercase();
    let nee = needle.to_lowercase();
    if hay.len() != haystack.len() || nee.len() != needle.len() {
        return None; // lowercase changed byte lengths: offsets unreliable
    }
    let mut from = 0;
    while let Some(i) = hay[from..].find(&nee) {
        let start = from + i;
        let end = start + nee.len();
        let before = hay[..start].chars().next_back();
        let after = hay[end..].chars().next();
        let boundary =
            |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric() && c != '{' && c != '}');
        let inside_braces = hay[..start].rfind('{') > hay[..start].rfind('}');
        if boundary(before) && boundary(after) && !inside_braces {
            return Some(start);
        }
        from = end;
    }
    None
}

/// Ids referenced as `{iN}` in a step text.
pub fn references(text: &str) -> Vec<String> {
    let mut refs = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        let after = &rest[start + 1..];
        match after.find('}') {
            Some(end) => {
                let id = after[..end].trim();
                if is_ref_id(id) {
                    refs.push(id.to_string());
                }
                rest = &after[end + 1..];
            }
            None => break,
        }
    }
    refs
}

fn is_ref_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 12 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Render a validated recipe as Cooklang (with YAML front matter).
pub fn render(recipe: &StructuredRecipe, prov: &Provenance) -> Result<String, Vec<String>> {
    let problems = validate(recipe);
    if !problems.is_empty() {
        return Err(problems);
    }

    let mut out = String::new();
    out.push_str("---\n");
    meta(&mut out, "title", &recipe.titre);
    if let Some(d) = recipe
        .description
        .as_deref()
        .filter(|d| !d.trim().is_empty())
    {
        meta(&mut out, "description", d);
    }
    if let Some(p) = recipe.portions {
        out.push_str(&format!("servings: {p}\n"));
    }
    if let Some(m) = recipe.temps_preparation_min {
        out.push_str(&format!("prep time: {m} minutes\n"));
    }
    if let Some(m) = recipe.temps_cuisson_min {
        out.push_str(&format!("cook time: {m} minutes\n"));
    }
    meta(&mut out, "difficulty", &enum_str(&recipe.difficulte));
    meta(&mut out, "course", &enum_str(&recipe.type_plat));
    if !recipe.tags.is_empty() {
        let tags: Vec<String> = recipe.tags.iter().map(|t| json_str(t)).collect();
        out.push_str(&format!("tags: [{}]\n", tags.join(", ")));
    }
    if let Some(url) = &prov.url {
        meta(&mut out, "source", url);
    }
    if let Some(a) = prov.author.as_deref().or(prov.attribution.as_deref()) {
        meta(&mut out, "author", a);
    }
    meta(&mut out, "license", &prov.license);
    out.push_str("---\n\n");

    let by_id: HashMap<&str, &StructuredIngredient> = recipe
        .ingredients
        .iter()
        .map(|i| (i.id.as_str(), i))
        .collect();
    let mut first_use = BTreeSet::new();

    for step in &recipe.etapes {
        let mut line = String::new();
        let mut rest = step.texte.as_str();
        while let Some(start) = rest.find('{') {
            line.push_str(&clean_text(&rest[..start]));
            let after = &rest[start + 1..];
            let Some(end) = after.find('}') else {
                rest = after;
                break;
            };
            let id = after[..end].trim();
            if let Some(ing) = by_id.get(id) {
                let name = display_name(ing);
                if first_use.insert(id.to_string()) {
                    line.push_str(&format!("@{name}{{{}}}", quantity(ing)));
                } else {
                    line.push_str(&format!("@{name}{{}}"));
                }
            }
            rest = &after[end + 1..];
        }
        line.push_str(&clean_text(rest));
        if let Some(t) = step.minuteur_min.filter(|t| t.is_finite() && *t > 0.0) {
            line.push_str(&format!(" (~{{{}%minutes}})", fmt_num(t)));
        }
        out.push_str(line.trim());
        out.push_str("\n\n");
    }

    let cook = out.trim_end().to_string() + "\n";
    let distinct: BTreeSet<String> = recipe
        .ingredients
        .iter()
        .map(|i| display_name(i).to_lowercase())
        .collect();
    reparse(&cook, distinct.len())?;
    Ok(cook)
}

fn parser() -> &'static CooklangParser {
    static PARSER: OnceLock<CooklangParser> = OnceLock::new();
    PARSER.get_or_init(CooklangParser::canonical)
}

/// Parse a Cooklang text with the reference parser and check it declares the
/// expected number of distinct ingredients.
pub fn reparse(cook: &str, expected_ingredients: usize) -> Result<(), Vec<String>> {
    let result = parser().parse(cook);
    if result.report().has_errors() {
        return Err(result
            .report()
            .errors()
            .map(|e| format!("cooklang: {e}"))
            .collect());
    }
    let Some(parsed) = result.output() else {
        return Err(vec!["cooklang: aucun résultat de parsing".into()]);
    };
    let names: BTreeSet<String> = parsed
        .ingredients
        .iter()
        .map(|i| i.name.to_lowercase())
        .collect();
    if names.len() != expected_ingredients {
        return Err(vec![format!(
            "cooklang: {} ingrédients distincts attendus, {} trouvés ({:?})",
            expected_ingredients,
            names.len(),
            names
        )]);
    }
    Ok(())
}

fn meta(out: &mut String, key: &str, value: &str) {
    out.push_str(&format!("{key}: {}\n", json_str(value)));
}

/// JSON strings are valid YAML scalars: safest way to quote anything.
fn json_str(s: &str) -> String {
    serde_json::to_string(s.trim()).unwrap_or_else(|_| "\"\"".into())
}

fn enum_str<T: serde::Serialize>(v: &T) -> String {
    serde_json::to_value(v)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

fn quantity(ing: &StructuredIngredient) -> String {
    match (ing.quantite, ing.unite.as_deref().map(clean_unit)) {
        (Some(q), Some(u)) if !u.is_empty() => format!("{}%{u}", fmt_num(q)),
        (Some(q), _) => fmt_num(q),
        _ => String::new(),
    }
}

/// Cooklang quantity (`50%g`, `3`, or empty) for a quantity and a unit.
pub fn qty_str(q: Option<f64>, unit: Option<&str>) -> String {
    match (q, unit.map(clean_unit)) {
        (Some(q), Some(u)) if !u.is_empty() => format!("{}%{u}", fmt_num(q)),
        (Some(q), _) => fmt_num(q),
        _ => String::new(),
    }
}

/// Parse with the reference parser; only syntax errors matter.
pub fn check(cook: &str) -> Result<(), Vec<String>> {
    let result = parser().parse(cook);
    if result.report().has_errors() {
        return Err(result
            .report()
            .errors()
            .map(|e| format!("cooklang: {e}"))
            .collect());
    }
    Ok(())
}

/// One piece of a step, ready to be displayed by a user interface.
#[derive(Debug, Clone, PartialEq)]
pub enum StepItem {
    Text(String),
    Ingredient {
        name: String,
        quantity: Option<f64>,
        unit: Option<String>,
    },
    Timer {
        minutes: f64,
    },
}

/// Body of a `.cook` text: notes (`> …`) and steps.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Body {
    pub notes: Vec<String>,
    pub steps: Vec<Vec<StepItem>>,
}

/// Parse the body of a Cooklang text with the reference parser.
pub fn parse_body(cook: &str) -> Result<Body, Vec<String>> {
    use cooklang::{Content, Item, Value};
    let number = |v: &Value| match v {
        Value::Number(n) => Some(n.value()),
        Value::Range { start, .. } => Some(start.value()),
        Value::Text(_) => None,
    };
    let result = parser().parse(cook);
    let Some(recipe) = result.output() else {
        return Err(result
            .report()
            .errors()
            .map(|e| format!("cooklang: {e}"))
            .collect());
    };
    let mut body = Body::default();
    for content in recipe.sections.iter().flat_map(|s| &s.content) {
        let step = match content {
            Content::Text(t) => {
                body.notes.push(t.trim().to_string());
                continue;
            }
            Content::Step(step) => step,
        };
        let items = step
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Text { value } => Some(StepItem::Text(value.clone())),
                Item::Ingredient { index } => {
                    let i = &recipe.ingredients[*index];
                    Some(StepItem::Ingredient {
                        name: i.display_name().into_owned(),
                        quantity: i.quantity.as_ref().and_then(|q| number(q.value())),
                        unit: i
                            .quantity
                            .as_ref()
                            .and_then(|q| q.unit().map(str::to_string)),
                    })
                }
                Item::Timer { index } => {
                    let q = recipe.timers[*index].quantity.as_ref()?;
                    let factor = match q.unit().unwrap_or("minutes") {
                        u if u.starts_with('h') => 60.0,
                        u if u.starts_with('s') => 1.0 / 60.0,
                        _ => 1.0,
                    };
                    Some(StepItem::Timer {
                        minutes: number(q.value())? * factor,
                    })
                }
                Item::Cookware { index } => Some(StepItem::Text(
                    recipe.cookware[*index].display_name().to_string(),
                )),
                Item::InlineQuantity { index } => Some(StepItem::Text(
                    recipe.inline_quantities[*index].to_string(),
                )),
            })
            .collect();
        body.steps.push(items);
    }
    Ok(body)
}

pub fn fmt_num(v: f64) -> String {
    if (v - v.round()).abs() < 1e-9 {
        format!("{}", v.round() as i64)
    } else {
        let s = format!("{v:.2}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

/// Characters with a meaning in Cooklang are removed from free text.
fn clean_text(s: &str) -> String {
    s.replace('@', " à ")
        .replace('#', "n°")
        .replace('~', "≈")
        .replace(['{', '}', '\n', '\r'], " ")
        .replace("--", "–")
        .replace(">>", "»")
}

/// Leading "container" phrases that belong to the unit, not to the name.
const CONTAINERS: &[&str] = &[
    "tranches",
    "tranche",
    "gousses",
    "gousse",
    "pincées",
    "pincée",
    "feuilles",
    "feuille",
    "brins",
    "brin",
    "bottes",
    "botte",
    "sachets",
    "sachet",
    "boîtes",
    "boîte",
    "verres",
    "verre",
    "morceaux",
    "morceau",
    "cuillères à soupe",
    "cuillère à soupe",
    "cuillères à café",
    "cuillère à café",
    "c. à soupe",
    "c. à café",
    "pots",
    "pot",
    "bouquets",
    "bouquet",
];

/// Name shown in the Cooklang text: the LLM's `texte` without container
/// phrase ("tranches de pain de mie" → "pain de mie") nor alternative
/// ("huile ou beurre" → "huile"); falls back to the canonical name.
pub fn display_name(ing: &StructuredIngredient) -> String {
    let mut name = ing.texte.trim().to_string();
    let lower = name.to_lowercase();
    for c in CONTAINERS {
        for sep in [" de ", " d'", " d’"] {
            let prefix = format!("{c}{sep}");
            if lower.starts_with(&prefix) && lower.len() > prefix.len() + 1 {
                name = name[prefix.len()..].trim().to_string();
                break;
            }
        }
    }
    if let Some(i) = name.find(" ou ").filter(|i| *i > 0) {
        name.truncate(i);
    }
    let cleaned = clean_name(&name);
    if cleaned == "ingrédient" {
        clean_name(&ing.canonique)
    } else {
        cleaned
    }
}

fn clean_name(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| match c {
            '@' | '#' | '~' | '{' | '}' | '%' | '\n' | '\r' | '|' => ' ',
            c => c,
        })
        .collect();
    // Leading `& ? - + *` are Cooklang component modifiers.
    let cleaned = cleaned.trim_start_matches(|c: char| "&?-+*".contains(c) || c.is_whitespace());
    let name = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        "ingrédient".into()
    } else {
        name
    }
}

fn clean_unit(s: &str) -> String {
    s.replace(['%', '{', '}', '\n'], " ").trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::*;

    fn prov() -> Provenance {
        Provenance {
            source: "test".into(),
            external_id: "1".into(),
            url: Some("https://exemple.org/r/1".into()),
            license: "CC BY-SA 4.0".into(),
            attribution: None,
            author: Some("Alice".into()),
            original_lang: "fr".into(),
        }
    }

    fn galette() -> StructuredRecipe {
        StructuredRecipe {
            est_une_recette: true,
            raison_rejet: None,
            titre: "Galette complète".into(),
            description: None,
            portions: Some(2),
            temps_preparation_min: Some(10),
            temps_cuisson_min: Some(10),
            difficulte: Difficulty::Facile,
            type_plat: DishType::Plat,
            tags: vec!["bretagne".into()],
            ingredients: vec![
                StructuredIngredient {
                    id: "i1".into(),
                    canonique: "farine de sarrasin".into(),
                    texte: "farine de sarrasin".into(),
                    quantite: Some(125.0),
                    unite: Some("g".into()),
                    optionnel: false,
                },
                StructuredIngredient {
                    id: "i2".into(),
                    canonique: "oeuf".into(),
                    texte: "œufs".into(),
                    quantite: Some(3.0),
                    unite: None,
                    optionnel: false,
                },
            ],
            etapes: vec![
                StructuredStep {
                    texte: "Mélanger {i1} avec 25 cl d'eau.".into(),
                    minuteur_min: None,
                },
                StructuredStep {
                    texte: "Cuire la galette, casser {i2} au centre et servir avec {i1} restant."
                        .into(),
                    minuteur_min: Some(3.0),
                },
            ],
        }
    }

    #[test]
    fn renders_and_reparses() {
        let cook = render(&galette(), &prov()).expect("valid");
        assert!(cook.contains("@farine de sarrasin{125%g}"), "{cook}");
        assert!(cook.contains("@œufs{3}"), "{cook}");
        assert!(cook.contains("~{3%minutes}"), "{cook}");
        assert!(cook.contains("title: \"Galette complète\""));
    }

    #[test]
    fn body_is_structured_for_display() {
        let cook = render(&galette(), &prov()).expect("valid");
        let cook = cook.replacen("---\n\n", "---\n\n> Adaptée : essai.\n\n", 1);
        let body = parse_body(&cook).unwrap();
        assert_eq!(body.notes, vec!["Adaptée : essai.".to_string()]);
        assert_eq!(body.steps.len(), 2);
        assert_eq!(
            body.steps[0][1],
            StepItem::Ingredient {
                name: "farine de sarrasin".into(),
                quantity: Some(125.0),
                unit: Some("g".into())
            }
        );
        assert!(body.steps[1].contains(&StepItem::Timer { minutes: 3.0 }));
    }

    #[test]
    fn detects_unused_and_unknown() {
        let mut r = galette();
        r.etapes[1].texte = "Cuire avec {i9}.".into();
        r.etapes[0].texte = "Mélanger {i1}.".into();
        let errs = validate(&r);
        assert!(errs.iter().any(|e| e.contains("{i9}")), "{errs:?}");
        assert!(errs.iter().any(|e| e.contains("`i2`")), "{errs:?}");
    }

    #[test]
    fn repairs_missing_references() {
        let mut r = galette();
        r.etapes[0].texte = "Mélanger la farine de sarrasin avec 25 cl d'eau.".into();
        r.etapes[1].texte = "Cuire la galette, casser {i2} au centre {i7}.".into();
        let fixes = repair(&mut r);
        assert_eq!(fixes, 2);
        assert!(r.etapes[0].texte.contains("{i1}"), "{:?}", r.etapes[0]);
        assert!(validate(&r).is_empty(), "{:?}", validate(&r));

        let mut r = galette();
        r.etapes[0].texte = "Préparer la pâte.".into();
        r.etapes[1].texte = "Cuire, casser {i2} au centre.".into();
        repair(&mut r);
        assert_eq!(r.etapes[0].texte, "Préparer {i1}.");
        assert!(validate(&r).is_empty());
    }

    #[test]
    fn display_names() {
        let mut i = galette().ingredients[0].clone();
        i.texte = "tranches de pain de mie".into();
        assert_eq!(display_name(&i), "pain de mie");
        i.texte = "gousses d'ail".into();
        assert_eq!(display_name(&i), "ail");
        i.texte = "huile d'olive ou beurre fondu".into();
        assert_eq!(display_name(&i), "huile d'olive");
        i.texte = "noix de coco râpée".into();
        assert_eq!(display_name(&i), "noix de coco râpée");
    }

    #[test]
    fn escapes_special_chars() {
        let mut r = galette();
        r.etapes[0].texte = "Mélanger {i1} #1 @ 20 °C ~ 2 min.".into();
        let cook = render(&r, &prov()).expect("valid");
        assert!(!cook.contains("#1"));
    }

    #[test]
    fn repair_json_fixes_common_shapes() {
        let mut v = serde_json::json!({
            "est_une_recette": true,
            "titre": "Thé glacé",
            "portions": "4 personnes",
            "type_plat": "Boisson",
            "ingredients": [
                {"id": "i1", "canonique": "thé", "quantite": "2"},
                null,
                {"id": "i2", "nom": "menthe fraîche", "canonique": "menthe"}
            ],
            "etapes": ["Infuser {i1}.", {"text": "Ajouter {i2}.", "minuteur_min": "5"}]
        });
        assert!(repair_json(&mut v) >= 7);
        let r: StructuredRecipe = serde_json::from_value(v).unwrap();
        assert_eq!(r.portions, Some(4));
        assert_eq!(r.difficulte, crate::contracts::Difficulty::Moyen);
        assert_eq!(r.type_plat, crate::contracts::DishType::Boisson);
        assert_eq!(r.ingredients.len(), 2);
        assert_eq!(r.ingredients[0].texte, "thé");
        assert_eq!(r.ingredients[0].quantite, Some(2.0));
        assert_eq!(r.ingredients[1].texte, "menthe fraîche");
        assert_eq!(r.etapes[0].texte, "Infuser {i1}.");
        assert_eq!(r.etapes[1].minuteur_min, Some(5.0));
    }
}
