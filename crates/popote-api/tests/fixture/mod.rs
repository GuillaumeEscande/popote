//! A small catalog for tests: the API tests and the browser tests
//! (`cargo run -p popote-api --example fixture`).
#![allow(dead_code)]

use std::path::{Path, PathBuf};

use popote_catalog::{Catalog, PublishIngredient, PublishInput, RuleRow, RuleStatus};
use popote_core::substitute::{Rule, obvious_allergens};

/// (title, course, minutes, quality, ingredients as `name/category`).
pub type Dish = (
    &'static str,
    &'static str,
    u32,
    f64,
    &'static [&'static str],
);

pub const DISHES: &[Dish] = &[
    (
        "Omelette au fromage",
        "plat",
        10,
        0.9,
        &["oeuf/oeuf", "fromage/fromage", "sel/epice"],
    ),
    (
        "Quiche lorraine",
        "plat",
        60,
        0.8,
        &[
            "oeuf/oeuf",
            "lardon/viande",
            "crème/produit_laitier",
            "farine/cereale_feculent",
        ],
    ),
    (
        "Salade de tomates",
        "entree",
        5,
        0.7,
        &["tomate/legume", "sel/epice"],
    ),
    (
        "Gâteau au yaourt",
        "dessert",
        45,
        0.6,
        &[
            "oeuf/oeuf",
            "yaourt/produit_laitier",
            "farine/cereale_feculent",
            "sucre/sucre",
        ],
    ),
    (
        "Compote",
        "dessert",
        20,
        0.5,
        &["pomme/fruit", "sucre/sucre"],
    ),
];

pub fn fill(catalog: &Catalog, dishes: &[Dish]) {
    catalog
        .seed_pantry(&["sel".into(), "sucre".into()])
        .unwrap();
    for (title, course, minutes, quality, list) in dishes {
        let mut ingredients = Vec::new();
        let mut cook = format!("---\ntitle: \"{title}\"\n---\n\nMélanger");
        for i in *list {
            let (name, category) = i.split_once('/').unwrap();
            let (id, _) = catalog.resolve_ingredient(name, name, false).unwrap();
            catalog.set_classification(&id, category, None).unwrap();
            catalog
                .set_allergens(&id, &obvious_allergens(name, Some(category)))
                .unwrap();
            cook.push_str(&format!(" @{name}{{2%g}}"));
            ingredients.push(PublishIngredient {
                ingredient_id: id,
                name: name.into(),
                quantity: Some(2.0),
                unit: Some("g".into()),
                optional: false,
                role: None,
                cook_name: Some(name.into()),
            });
        }
        cook.push_str(".\n\nCuire (~{5%minutes}).\n");
        catalog
            .publish(&PublishInput {
                item_key: format!("t:{title}"),
                title: title.to_string(),
                description: None,
                cook,
                servings: Some(4),
                prep_min: Some(*minutes),
                cook_min: None,
                difficulty: "facile".into(),
                course: course.to_string(),
                quality: *quality,
                author: Some("Alice".into()),
                source: "test".into(),
                source_url: Some("https://exemple.org".into()),
                license: "CC BY-SA 4.0".into(),
                attribution: None,
                tags: vec!["maison".into(), course.to_string()],
                techniques: vec![],
                ingredients,
            })
            .unwrap();
    }
    let (from, _) = catalog
        .resolve_ingredient("lardon", "lardons", false)
        .unwrap();
    let (to, _) = catalog
        .resolve_ingredient("tofu fumé", "tofu fumé", false)
        .unwrap();
    catalog
        .set_classification(&to, "legumineuse", None)
        .unwrap();
    catalog
        .set_allergens(&to, &obvious_allergens("tofu fumé", None))
        .unwrap();
    let rule = RuleRow {
        rule: Rule {
            id: 0,
            from_id: from,
            to_id: to,
            level: 1,
            ratio: 1.0,
            unit_from: None,
            unit_to: None,
            max_share: None,
            roles: None,
            courses: None,
            excluded_techniques: vec![],
            confidence: 0.8,
            consequence: Some("Moins salé.".into()),
            adjustments: None,
        },
        origin: "manual".into(),
        status: RuleStatus::Approved,
        note: None,
        updated_at: None,
    };
    catalog.upsert_rule(&rule, true).unwrap();
}

/// Write a snapshot of `dishes` next to its final name, then rename it.
pub fn install(dir: &Path, dishes: &[Dish]) -> PathBuf {
    let work = dir.join(format!("work-{}.db", dishes.len()));
    let catalog = Catalog::open(&work).unwrap();
    fill(&catalog, dishes);
    let new = dir.join("popote.db.new");
    catalog.export(&new).unwrap();
    let path = dir.join("popote.db");
    std::fs::rename(new, &path).unwrap();
    path
}
