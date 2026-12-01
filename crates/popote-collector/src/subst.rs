//! `popote substitutes …`, `popote show --without/--diet` and the rule files
//! (Phase 8). The logic is in `popote_core::substitute`; this module only
//! reads and writes files and prints.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use popote_catalog::substitutions::RuleFilter;
use popote_catalog::{Catalog, RecipeFull, RuleRow, RuleStatus};
use popote_core::substitute::{
    Alternative, Choice, Diet, Knowledge, Need, Query, RecipeContext, Rule, adapt, alternatives,
};
use popote_core::{Role, Technique};
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------- rule files

/// One rule in `data/substitutions/*.toml`, with French keys like the LLM
/// prompt. Ingredients are written by id or by name.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileRule {
    pub de: String,
    pub vers: String,
    #[serde(default = "one")]
    pub ratio: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unite_de: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unite_vers: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part_max: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roles: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plats: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub techniques_exclues: Vec<String>,
    pub confiance: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consequence: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ajustements: Option<String>,
    /// 1 = always valid; default: 1 without roles/dishes/techniques, else 2.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub niveau: Option<u8>,
    /// approved (default) | rejected | proposed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub statut: Option<String>,
    /// manual (default) | llm.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origine: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

fn one() -> f64 {
    1.0
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct RuleFile {
    #[serde(default)]
    regle: Vec<FileRule>,
}

/// File where reviewed LLM proposals are written, so that the review is
/// versioned and survives a rebuild of the catalog.
pub const REVIEWED_FILE: &str = "llm-reviewed.toml";

fn ingredient_ref(catalog: &Catalog, name: &str) -> Result<String> {
    let name = name.trim();
    if catalog.ingredient_exists(name)? {
        return Ok(name.to_string());
    }
    if let Some(id) = catalog.lookup_ingredient(name)? {
        return Ok(id);
    }
    // Rules may mention ingredients no recipe uses yet (compote de pomme).
    Ok(catalog.resolve_ingredient(name, name, true)?.0)
}

pub fn file_rule_to_row(catalog: &Catalog, f: &FileRule) -> Result<RuleRow> {
    let parse_list = |list: &Option<Vec<String>>, what: &str| -> Result<Option<Vec<String>>> {
        list.as_ref()
            .map(|l| {
                l.iter()
                    .map(|x| {
                        let n = popote_core::text::normalize(x).replace([' ', '-'], "_");
                        if what == "plat" && !popote_pipeline::propose::COURSES.contains(&n.as_str()) {
                            bail!("plat inconnu `{x}`");
                        }
                        Ok(n)
                    })
                    .collect()
            })
            .transpose()
    };
    let roles = f
        .roles
        .as_ref()
        .map(|l| {
            l.iter()
                .map(|r| Role::parse(r).with_context(|| format!("rôle inconnu `{r}`")))
                .collect::<Result<Vec<_>>>()
        })
        .transpose()?;
    let excluded = f
        .techniques_exclues
        .iter()
        .map(|t| Technique::parse(t).with_context(|| format!("technique inconnue `{t}`")))
        .collect::<Result<Vec<_>>>()?;
    let courses = parse_list(&f.plats, "plat")?;
    let contextual = roles.is_some() || courses.is_some() || !excluded.is_empty();
    Ok(RuleRow {
        rule: Rule {
            id: 0,
            from_id: ingredient_ref(catalog, &f.de)?,
            to_id: ingredient_ref(catalog, &f.vers)?,
            level: f.niveau.unwrap_or(if contextual { 2 } else { 1 }),
            ratio: f.ratio,
            unit_from: f.unite_de.clone(),
            unit_to: f.unite_vers.clone(),
            max_share: f.part_max,
            roles,
            courses,
            excluded_techniques: excluded,
            confidence: f.confiance,
            consequence: f.consequence.clone(),
            adjustments: f.ajustements.clone(),
        },
        origin: f.origine.clone().unwrap_or_else(|| "manual".into()),
        status: RuleStatus::parse(f.statut.as_deref().unwrap_or("approved"))?,
        note: f.note.clone(),
        updated_at: None,
    })
}

fn to_file_rule(catalog: &Catalog, r: &RuleRow) -> Result<FileRule> {
    let _ = catalog;
    Ok(FileRule {
        de: r.rule.from_id.clone(),
        vers: r.rule.to_id.clone(),
        ratio: r.rule.ratio,
        unite_de: r.rule.unit_from.clone(),
        unite_vers: r.rule.unit_to.clone(),
        part_max: r.rule.max_share,
        roles: r
            .rule
            .roles
            .as_ref()
            .map(|l| l.iter().map(|x| x.as_str().to_string()).collect()),
        plats: r.rule.courses.clone(),
        techniques_exclues: r
            .rule
            .excluded_techniques
            .iter()
            .map(|t| t.as_str().to_string())
            .collect(),
        confiance: (r.rule.confidence * 100.0).round() / 100.0,
        consequence: r.rule.consequence.clone(),
        ajustements: r.rule.adjustments.clone(),
        niveau: Some(r.rule.level),
        statut: Some(r.status.as_str().to_string()),
        origine: Some(r.origin.clone()),
        note: r.note.clone(),
    })
}

/// Load every `*.toml` of the rules directory. Files win over the catalog
/// (they are the reviewed, versioned truth).
pub fn load(catalog: &Catalog, dir: &Path) -> Result<(usize, Vec<String>)> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .with_context(|| format!("lire {}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "toml"))
        .collect();
    files.sort();
    let mut n = 0;
    let mut errors = Vec::new();
    for path in files {
        let text = std::fs::read_to_string(&path)?;
        let file: RuleFile =
            toml::from_str(&text).with_context(|| format!("analyser {}", path.display()))?;
        for (i, f) in file.regle.iter().enumerate() {
            match file_rule_to_row(catalog, f).and_then(|row| catalog.upsert_rule(&row, true)) {
                Ok(_) => n += 1,
                Err(e) => errors.push(format!(
                    "{} règle {} ({} → {}) : {e:#}",
                    path.file_name().unwrap_or_default().to_string_lossy(),
                    i + 1,
                    f.de,
                    f.vers
                )),
            }
        }
    }
    Ok((n, errors))
}

/// Write the reviewed LLM rules (approved and rejected) to `llm-reviewed.toml`.
pub fn export_reviewed(catalog: &Catalog, dir: &Path) -> Result<(PathBuf, usize)> {
    let mut rows: Vec<RuleRow> = catalog
        .rules(&RuleFilter {
            origin: Some("llm".into()),
            ..Default::default()
        })?
        .into_iter()
        .filter(|r| r.status != RuleStatus::Proposed)
        .collect();
    rows.sort_by(|a, b| {
        (&a.rule.from_id, &a.rule.to_id).cmp(&(&b.rule.from_id, &b.rule.to_id))
    });
    let file = RuleFile {
        regle: rows
            .iter()
            .map(|r| to_file_rule(catalog, r))
            .collect::<Result<_>>()?,
    };
    std::fs::create_dir_all(dir)?;
    let path = dir.join(REVIEWED_FILE);
    let header = "# Propositions du LLM relues avec `popote substitutes review`.\n\
                  # Généré automatiquement : modifier via la page de relecture.\n\n";
    std::fs::write(&path, format!("{header}{}", toml::to_string_pretty(&file)?))?;
    Ok((path, rows.len()))
}

// ---------------------------------------------------------------- display

pub fn print_rules(catalog: &Catalog, rows: &[RuleRow]) -> Result<()> {
    if rows.is_empty() {
        println!("Aucune règle.");
        return Ok(());
    }
    println!(
        "{:>4}  {:<22} {:<24} {:>6} {:>5}  {:<9} {:<8} CONTEXTE",
        "ID", "DE", "VERS", "RATIO", "CONF", "STATUT", "ORIGINE"
    );
    for r in rows {
        let mut ctx = Vec::new();
        if let Some(roles) = &r.rule.roles {
            ctx.push(format!(
                "rôles {}",
                roles.iter().map(|x| x.as_str()).collect::<Vec<_>>().join(",")
            ));
        }
        if let Some(c) = &r.rule.courses {
            ctx.push(format!("plats {}", c.join(",")));
        }
        if !r.rule.excluded_techniques.is_empty() {
            ctx.push(format!(
                "sauf {}",
                r.rule
                    .excluded_techniques
                    .iter()
                    .map(|t| t.as_str())
                    .collect::<Vec<_>>()
                    .join(",")
            ));
        }
        if let Some(s) = r.rule.max_share {
            ctx.push(format!("≤ {} %", (s * 100.0).round()));
        }
        let ratio = match (&r.rule.unit_from, &r.rule.unit_to) {
            (_, Some(to)) => format!("{}{to}", popote_core::cook::fmt_num(r.rule.ratio)),
            _ => format!("×{}", popote_core::cook::fmt_num(r.rule.ratio)),
        };
        println!(
            "{:>4}  {:<22} {:<24} {:>6} {:>5.2}  {:<9} {:<8} {}",
            r.rule.id,
            popote_llm::truncate(&catalog.ingredient_name(&r.rule.from_id)?, 21),
            popote_llm::truncate(&catalog.ingredient_name(&r.rule.to_id)?, 23),
            ratio,
            r.rule.confidence,
            r.status.as_str(),
            r.origin,
            ctx.join(" · ")
        );
        if let Some(c) = &r.rule.consequence {
            println!("{:>6}↳ {c}", "");
        }
    }
    Ok(())
}

fn alt_line(a: &Alternative) -> String {
    let mut s = format!("{}  (confiance {:.2})", a.describe(), a.confidence);
    if let Some(c) = &a.consequence {
        s.push_str(&format!(" — {c}"));
    }
    if let Some(adj) = &a.adjustments {
        s.push_str(&format!(" [{adj}]"));
    }
    if !a.introduces.is_empty() {
        let l: Vec<&str> = a.introduces.iter().map(|x| x.label()).collect();
        s.push_str(&format!(" ⚠️ contient : {}", l.join(", ")));
    }
    s
}

pub struct AdaptOptions {
    /// Words typed after `--without` (`glucose`, `oeufs`).
    pub without: Vec<String>,
    /// What the user has (`None`: every known alternative).
    pub have: Option<BTreeSet<String>>,
    pub diets: BTreeSet<Diet>,
}

/// Recipe ingredients matching a word: the word's family, or the name.
fn matches_word(catalog: &Catalog, row_id: &str, row_name: &str, word: &str) -> Result<bool> {
    let fam = catalog.lookup_family(&word.replace(['-', '_'], " "))?;
    if fam.iter().any(|f| f == row_id) {
        return Ok(true);
    }
    let w = popote_core::text::normalize(&word.replace(['-', '_'], " "));
    let n = popote_core::text::normalize(row_name);
    Ok(!w.is_empty() && (n == w || n.split(' ').any(|x| x == w || popote_core::text::singularize_fr(x) == popote_core::text::singularize_fr(&w))))
}

/// Print the alternatives and the adapted recipe (decision D14: computed
/// when displayed, never stored).
pub fn show_adapted(
    catalog: &Catalog,
    k: &Knowledge,
    r: &RecipeFull,
    opts: &AdaptOptions,
) -> Result<()> {
    let ctx = RecipeContext {
        course: r.course.clone(),
        techniques: r
            .techniques
            .iter()
            .filter_map(|t| Technique::parse(t))
            .collect(),
    };
    let available = opts.have.as_ref().map(|h| {
        let mut a = h.clone();
        a.extend(catalog.pantry().unwrap_or_default());
        a
    });
    // `--without oeufs` excludes the whole family (no egg yolk for eggs).
    let mut excluded = BTreeSet::new();
    for w in &opts.without {
        excluded.extend(catalog.lookup_family(&w.replace(['-', '_'], " "))?);
    }
    let mut choices = Vec::new();
    let mut unknown_words: Vec<&String> = opts.without.iter().collect();
    println!("── Adaptation ──");
    for row in &r.ingredients {
        let mut reasons = Vec::new();
        for w in &opts.without {
            if matches_word(catalog, &row.id, &row.name, w)? {
                reasons.push(format!("sans {w}"));
                unknown_words.retain(|x| *x != w);
            }
        }
        let broken = k.violated_diets(&row.id, &opts.diets);
        for d in &broken {
            reasons.push(d.as_str().to_string());
        }
        if reasons.is_empty() {
            continue;
        }
        let role = row.role.as_deref().and_then(Role::parse);
        println!(
            "\n  {} ({}{})",
            row.name,
            reasons.join(", "),
            role.map(|r| format!(", rôle : {}", r.as_str()))
                .unwrap_or_default()
        );
        let cook_names = if row.cook_names.is_empty() {
            vec![row.name.clone()]
        } else {
            row.cook_names.clone()
        };
        if row.optional {
            println!("    ✂️  facultatif : retiré");
            choices.push(Choice {
                cook_names,
                original_name: row.name.clone(),
                alternative: None,
                quantity: row.quantity,
                unit: row.unit.clone(),
            });
            continue;
        }
        let need = Need {
            ingredient_id: row.id.clone(),
            quantity: row.quantity,
            unit: row.unit.clone(),
            role,
        };
        let q = Query {
            available: available.as_ref(),
            diets: opts.diets.clone(),
            full_only: true,
            excluded: Some(&excluded),
        };
        let alts = alternatives(k, &need, &ctx, &q);
        if alts.is_empty() {
            println!("    ✗ aucune alternative connue{}", if available.is_some() { " avec ce que tu as" } else { "" });
            continue;
        }
        for (i, a) in alts.iter().take(4).enumerate() {
            println!("    {} {}", if i == 0 { "🔁" } else { "  ·" }, alt_line(a));
        }
        choices.push(Choice {
            cook_names,
            original_name: row.name.clone(),
            alternative: Some(alts[0].clone()),
            quantity: row.quantity,
            unit: row.unit.clone(),
        });
    }
    for w in unknown_words {
        println!("\n  (« {w} » n'est pas dans cette recette)");
    }
    if choices.is_empty() {
        println!("\n  Rien à adapter.");
        return Ok(());
    }
    match adapt(&r.cook, &choices) {
        Ok(cook) => {
            println!("\n── Recette adaptée (non enregistrée) ──\n");
            println!("{}", cook.trim_end());
        }
        Err(errs) => println!("\n  ⚠️ adaptation impossible : {}", errs.join("; ")),
    }
    Ok(())
}

pub fn parse_diets(list: &[String]) -> Result<BTreeSet<Diet>> {
    list.iter()
        .flat_map(|s| s.split(','))
        .filter(|s| !s.trim().is_empty())
        .map(|s| {
            Diet::parse(s).with_context(|| {
                format!(
                    "régime inconnu `{s}` ; possibles : {}",
                    Diet::ALL.iter().map(|d| d.as_str()).collect::<Vec<_>>().join(", ")
                )
            })
        })
        .collect()
}
