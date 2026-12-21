//! The short list read by the API must lead to the same dice as reading
//! every recipe.

use popote_catalog::{Catalog, PublishIngredient, PublishInput};
use popote_query::{DiceRequest, Reference, Selection, parse_diets, roll_dice};

const WORDS: &[(&str, &str)] = &[
    ("oeuf", "oeuf"),
    ("farine", "cereale_feculent"),
    ("lait", "produit_laitier"),
    ("tomate", "legume"),
    ("pomme", "fruit"),
    ("poulet", "viande"),
    ("riz", "cereale_feculent"),
    ("carotte", "legume"),
];

#[test]
fn short_list_gives_the_same_dice() {
    let dir = std::env::temp_dir().join(format!("popote-dice-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let full = Catalog::open(dir.join("work.db")).unwrap();
    for (name, category) in WORDS {
        let (id, _) = full.resolve_ingredient(name, name, false).unwrap();
        full.set_classification(&id, category, None).unwrap();
        full.set_allergens(&id, &Default::default()).unwrap();
    }
    // One recipe per combination of ingredients.
    for mask in 1u32..256 {
        let ingredients = (0..WORDS.len())
            .filter(|i| mask & (1 << i) != 0)
            .map(|i| PublishIngredient {
                ingredient_id: WORDS[i].0.into(),
                name: WORDS[i].0.into(),
                quantity: None,
                unit: None,
                optional: false,
                role: None,
                cook_name: None,
            })
            .collect();
        full.publish(&PublishInput {
            item_key: format!("t:{mask}"),
            title: format!("Recette {mask}"),
            description: None,
            cook: "Cuire.\n".into(),
            servings: None,
            prep_min: None,
            cook_min: None,
            difficulty: "facile".into(),
            course: "plat".into(),
            quality: f64::from(mask * 37 % 100) / 100.0,
            author: None,
            source: "test".into(),
            source_url: None,
            license: "CC0".into(),
            attribution: None,
            tags: vec![],
            techniques: vec![],
            ingredients,
        })
        .unwrap();
    }
    let path = dir.join("snapshot.db");
    full.export(&path).unwrap();
    let snap = Catalog::open_snapshot(&path, 1024).unwrap();
    let (rf, rs) = (
        Reference::load(&full).unwrap(),
        Reference::load(&snap).unwrap(),
    );

    for (wanted, diet) in [
        ("oeuf", ""),
        ("oeuf farine lait", ""),
        ("tomate riz", "vegetarien"),
        ("pomme poulet carotte", ""),
    ] {
        let dice = |catalog: &Catalog, reference: &Reference, selection| {
            let r = DiceRequest {
                wanted: wanted.split(' ').map(String::from).collect(),
                pantry: None,
                diets: parse_diets(&[diet.to_string()]).unwrap(),
                seed: Some(1),
                pool: 8,
                substitutes: true,
                min_confidence: 0.6,
                max_substitutions: 2,
                selection,
            };
            let o = roll_dice(catalog, reference, &r).unwrap();
            let faces: Vec<String> = o.ranked[..o.faces]
                .iter()
                .map(|s| s.recipe_id.clone())
                .collect();
            (faces, o.pick, o.candidates)
        };
        let exact = dice(&full, &rf, Selection::All);
        assert!(!exact.0.is_empty());
        assert_eq!(
            exact,
            dice(&snap, &rs, Selection::Shortlist(60)),
            "{wanted}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}
