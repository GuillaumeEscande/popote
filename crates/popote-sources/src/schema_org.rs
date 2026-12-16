//! Generic extractor for pages publishing a `schema.org/Recipe`, either as
//! JSON-LD or as HTML microdata (both are merged: some sites put times in
//! JSON-LD and ingredients in microdata).

use popote_core::{ExtractedIngredient, ExtractedRecipe, ExtractedStep};
use scraper::{ElementRef, Html, Selector};
use serde_json::Value;

use crate::util::{iso_duration_minutes, squash};

#[derive(Debug, Default)]
pub struct SchemaRecipe {
    pub name: Option<String>,
    pub description: Option<String>,
    pub yield_: Option<String>,
    pub prep: Option<u32>,
    pub cook: Option<u32>,
    pub total: Option<u32>,
    pub category: Option<String>,
    pub keywords: Vec<String>,
    pub author: Option<String>,
    pub ingredients: Vec<String>,
    pub steps: Vec<String>,
    /// Rating normalized to [0, 1] and number of votes.
    pub rating: Option<f64>,
    pub rating_count: Option<u64>,
}

pub fn parse(doc: &Html) -> Option<SchemaRecipe> {
    let mut r = SchemaRecipe::default();
    let mut found = false;
    if let Some(ld) = json_ld_recipe(doc) {
        found = true;
        fill_from_json_ld(&mut r, &ld);
    }
    if fill_from_microdata(&mut r, doc) {
        found = true;
    }
    found.then_some(r)
}

impl SchemaRecipe {
    pub fn into_extracted(self, fallback_title: &str, lang: &str) -> ExtractedRecipe {
        ExtractedRecipe {
            provenance: None,
            lang: lang.to_string(),
            title: self.name.unwrap_or_else(|| fallback_title.to_string()),
            description: self.description,
            servings: self.yield_,
            prep_min: self.prep,
            cook_min: self.cook,
            total_min: self.total,
            category: self.category,
            tags: self.keywords,
            ingredients: self
                .ingredients
                .into_iter()
                .map(|raw| ExtractedIngredient { section: None, raw })
                .collect(),
            steps: self
                .steps
                .into_iter()
                .map(|text| ExtractedStep {
                    section: None,
                    text,
                })
                .collect(),
            signals: popote_core::RankSignals {
                rating: self.rating,
                rating_count: self.rating_count,
                ..Default::default()
            },
            ..Default::default()
        }
    }
}

fn json_ld_recipe(doc: &Html) -> Option<Value> {
    let sel = Selector::parse(r#"script[type="application/ld+json"]"#).ok()?;
    for script in doc.select(&sel) {
        let text: String = script.text().collect();
        // Some sites emit trailing commas or several objects; be lenient.
        let Ok(v) = serde_json::from_str::<Value>(text.trim()) else {
            continue;
        };
        if let Some(r) = find_recipe(&v) {
            return Some(r.clone());
        }
    }
    None
}

fn find_recipe(v: &Value) -> Option<&Value> {
    match v {
        Value::Array(a) => a.iter().find_map(find_recipe),
        Value::Object(o) => {
            let is_recipe = match o.get("@type") {
                Some(Value::String(t)) => t == "Recipe",
                Some(Value::Array(ts)) => ts.iter().any(|t| t == "Recipe"),
                _ => false,
            };
            if is_recipe {
                Some(v)
            } else {
                o.get("@graph").and_then(find_recipe)
            }
        }
        _ => None,
    }
}

fn text_of(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(squash(&html_unescape(s))).filter(|s| !s.is_empty()),
        Value::Number(n) => Some(n.to_string()),
        Value::Array(a) => a.iter().find_map(text_of),
        Value::Object(o) => o.get("name").or_else(|| o.get("text")).and_then(text_of),
        _ => None,
    }
}

fn fill_from_json_ld(r: &mut SchemaRecipe, v: &Value) {
    r.name = text_of(&v["name"]);
    r.description = text_of(&v["description"]);
    r.yield_ = text_of(&v["recipeYield"]);
    r.prep = v["prepTime"].as_str().and_then(iso_duration_minutes);
    r.cook = v["cookTime"].as_str().and_then(iso_duration_minutes);
    r.total = v["totalTime"].as_str().and_then(iso_duration_minutes);
    r.category = text_of(&v["recipeCategory"]);
    r.author = text_of(&v["author"]);
    r.keywords = match &v["keywords"] {
        Value::String(s) => s
            .split(',')
            .map(|k| k.trim().to_lowercase())
            .filter(|k| !k.is_empty())
            .collect(),
        Value::Array(a) => a
            .iter()
            .filter_map(text_of)
            .map(|k| k.to_lowercase())
            .collect(),
        _ => vec![],
    };
    if let Some(a) = v["recipeIngredient"].as_array() {
        r.ingredients = a.iter().filter_map(text_of).collect();
    }
    collect_instructions(&v["recipeInstructions"], &mut r.steps);
    let agg = &v["aggregateRating"];
    let num = |x: &Value| {
        x.as_f64()
            .or_else(|| x.as_str().and_then(|s| s.replace(',', ".").parse().ok()))
    };
    let count = num(&agg["ratingCount"])
        .or_else(|| num(&agg["reviewCount"]))
        .map(|c| c as u64);
    if let (Some(value), Some(count)) = (num(&agg["ratingValue"]), count.filter(|c| *c > 0)) {
        let best = num(&agg["bestRating"]).unwrap_or(5.0);
        let worst = num(&agg["worstRating"]).unwrap_or(1.0);
        if best > worst {
            r.rating = Some(((value - worst) / (best - worst)).clamp(0.0, 1.0));
            r.rating_count = Some(count);
        }
    }
}

fn collect_instructions(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) => out.extend(
            html_unescape(s)
                .split(['\n', '\r'])
                .map(squash)
                .filter(|s| !s.is_empty()),
        ),
        Value::Array(a) => a.iter().for_each(|x| collect_instructions(x, out)),
        Value::Object(o) => {
            if let Some(items) = o.get("itemListElement") {
                collect_instructions(items, out);
            } else if let Some(t) = o.get("text").and_then(text_of) {
                out.push(t);
            }
        }
        _ => {}
    }
}

fn fill_from_microdata(r: &mut SchemaRecipe, doc: &Html) -> bool {
    let sel = |s: &str| Selector::parse(s).expect("static selector");
    let ingredients: Vec<String> = doc
        .select(&sel(
            r#"[itemprop="recipeIngredient"], [itemprop="ingredients"]"#,
        ))
        .map(|e| squash(&e.text().collect::<String>()))
        .filter(|s| !s.is_empty())
        .collect();
    let mut steps = Vec::new();
    for e in doc.select(&sel(r#"[itemprop="recipeInstructions"]"#)) {
        let children: Vec<String> = e
            .select(&sel("li, p"))
            .map(|c| squash(&c.text().collect::<String>()))
            .filter(|s| !s.is_empty())
            .collect();
        if children.is_empty() {
            steps.extend(
                e.text()
                    .collect::<String>()
                    .split('\n')
                    .map(squash)
                    .filter(|s| !s.is_empty()),
            );
        } else {
            steps.extend(children);
        }
    }
    let found = !ingredients.is_empty() || !steps.is_empty();
    if r.ingredients.is_empty() {
        r.ingredients = ingredients;
    }
    if r.steps.is_empty() {
        r.steps = steps;
    }
    let attr_or_text = |name: &str| -> Option<String> {
        let e = doc
            .select(&sel(&format!(r#"[itemprop="{name}"]"#)))
            .next()?;
        prop_value(e)
    };
    if r.yield_.is_none() {
        r.yield_ = attr_or_text("recipeYield");
    }
    if r.prep.is_none() {
        r.prep = attr_or_text("prepTime").and_then(|v| iso_duration_minutes(&v));
    }
    if r.cook.is_none() {
        r.cook = attr_or_text("cookTime").and_then(|v| iso_duration_minutes(&v));
    }
    if r.total.is_none() {
        r.total = attr_or_text("totalTime").and_then(|v| iso_duration_minutes(&v));
    }
    if r.name.is_none() {
        r.name = doc
            .select(&sel("h1"))
            .next()
            .map(|e| squash(&e.text().collect::<String>()))
            .filter(|s| !s.is_empty());
    }
    found
}

fn prop_value(e: ElementRef<'_>) -> Option<String> {
    ["content", "datetime"]
        .iter()
        .find_map(|a| e.value().attr(a).map(str::to_string))
        .or_else(|| Some(squash(&e.text().collect::<String>())))
        .filter(|s| !s.is_empty())
}

fn html_unescape(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&#8217;", "’")
        .replace("&#039;", "'")
        .replace("&#39;", "'")
        .replace("&quot;", "\"")
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_json_ld_and_microdata() {
        let html = r#"<html><head><script type="application/ld+json">
        {"@context":"http://schema.org","@type":"Recipe","name":"Tarte","prepTime":"PT20M","cookTime":"PT40M"}
        </script></head><body>
        <span itemprop="recipeYield">6 personnes</span>
        <ul><li itemprop="recipeIngredient"> 250 g de cassis</li><li itemprop="recipeIngredient">2 œufs</li></ul>
        <div itemprop="recipeInstructions"><p>Préchauffer.</p><p>Cuire.</p></div>
        </body></html>"#;
        let doc = Html::parse_document(html);
        let r = parse(&doc).unwrap();
        assert_eq!(r.name.as_deref(), Some("Tarte"));
        assert_eq!(r.prep, Some(20));
        assert_eq!(r.ingredients, vec!["250 g de cassis", "2 œufs"]);
        assert_eq!(r.steps, vec!["Préchauffer.", "Cuire."]);
        assert_eq!(r.yield_.as_deref(), Some("6 personnes"));
    }
}
