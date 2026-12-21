//! Compare the dice with the short list (API) to the exact one (CLI).
//!
//! cargo run --release -p popote-query --example compare -- data/popote.db snapshot.db [short list]

use std::path::Path;
use std::time::Instant;

use anyhow::Result;
use popote_catalog::Catalog;
use popote_query::{DiceRequest, Reference, Selection, parse_diets, roll_dice};

const INPUTS: &[(&str, &str)] = &[
    ("oeufs jambon fromage", ""),
    ("tomate", ""),
    ("oeuf", ""),
    ("farine sucre", ""),
    ("poulet citron", ""),
    ("chocolat farine", "sans-oeuf"),
    ("carottes oignon", "vegetarien"),
    ("pomme de terre lardons creme", ""),
    ("saumon aneth", ""),
    ("riz lait", "sans-gluten"),
    ("pois chiches", "vegan"),
    ("courgette fromage de chevre", ""),
    ("boeuf carotte vin rouge", ""),
    ("pates tomate basilic parmesan", ""),
    ("banane", "sans-lactose"),
    ("crevettes ail", ""),
    ("pommes cannelle", "vegan"),
    ("champignons creme", "vegetarien"),
    ("lentilles saucisse", ""),
    ("amandes miel", "sans-gluten"),
    ("aubergine", "vegan"),
    ("fraise creme", "sans-oeuf"),
];

fn main() -> Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let full = Catalog::open(&a[0])?;
    let snap = Catalog::open_snapshot(Path::new(&a[1]), 8192)?;
    let size = a.get(2).map_or(Ok(400), |n| n.parse())?;
    let (rf, rs) = (Reference::load(&full)?, Reference::load(&snap)?);
    let (mut same, mut total) = (0, 0);
    for (words, diet) in INPUTS {
        // Families of several words are typed with dashes in this list.
        let wanted: Vec<String> = words
            .replace("pomme de terre", "pomme-de-terre")
            .replace("fromage de chevre", "fromage-de-chevre")
            .replace("vin rouge", "vin-rouge")
            .replace("pois chiches", "pois-chiches")
            .split(' ')
            .map(String::from)
            .collect();
        let mut r = DiceRequest {
            wanted,
            pantry: None,
            diets: parse_diets(&[diet.to_string()])?,
            seed: Some(1),
            pool: 8,
            substitutes: true,
            min_confidence: 0.6,
            max_substitutions: 2,
            selection: Selection::All,
        };
        let t = Instant::now();
        let exact = roll_dice(&full, &rf, &r)?;
        let t_exact = t.elapsed();
        r.selection = Selection::Shortlist(size);
        let t = Instant::now();
        let short = roll_dice(&snap, &rs, &r)?;
        let t_short = t.elapsed();
        let ids = |o: &popote_query::DiceOutcome| -> Vec<(String, i64)> {
            o.ranked[..o.faces]
                .iter()
                .map(|s| (s.recipe_id.clone(), (s.score * 1000.0) as i64))
                .collect()
        };
        let (e, s) = (ids(&exact), ids(&short));
        let common = e.iter().filter(|x| s.contains(x)).count();
        same += common;
        total += e.len();
        println!(
            "{words:<32} {diet:<12} {common}/{} faces communes  exact {:>6.1} ms  présélection {:>5.1} ms  ({} candidates)",
            e.len(),
            t_exact.as_secs_f64() * 1e3,
            t_short.as_secs_f64() * 1e3,
            short.candidates
        );
    }
    println!("\nTotal : {same}/{total} faces identiques");
    Ok(())
}
