//! Substitution rules and allergens (Phase 8): storage side. The logic lives
//! in `popote_core::substitute`; this module loads and saves its inputs.

use std::collections::{BTreeSet, HashMap};

use anyhow::{Result, bail};
use popote_core::substitute::{Allergen, IngredientInfo, Knowledge, Rule, obvious_allergens};
use rusqlite::{OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};

use crate::{Catalog, json_list};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RuleStatus {
    Proposed,
    Approved,
    Rejected,
}

impl RuleStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            RuleStatus::Proposed => "proposed",
            RuleStatus::Approved => "approved",
            RuleStatus::Rejected => "rejected",
        }
    }

    pub fn parse(s: &str) -> Result<Self> {
        Ok(match s {
            "proposed" => RuleStatus::Proposed,
            "approved" => RuleStatus::Approved,
            "rejected" => RuleStatus::Rejected,
            other => bail!("statut inconnu `{other}` (proposed|approved|rejected)"),
        })
    }
}

/// A rule as stored: the rule itself plus its review state.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleRow {
    #[serde(flatten)]
    pub rule: Rule,
    pub origin: String,
    pub status: RuleStatus,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
}

/// An ingredient worth proposing rules for, with how it is used.
#[derive(Debug, Clone, Serialize)]
pub struct ProposalSubject {
    pub id: String,
    pub name: String,
    pub category: Option<String>,
    pub recipes: u64,
    /// Roles it plays, most frequent first, with counts.
    pub roles: Vec<(String, u64)>,
    pub courses: Vec<(String, u64)>,
}

/// (recipe id, title, course, role of the ingredient there).
pub type RecipeUse = (String, String, Option<String>, Option<String>);

#[derive(Debug, Clone, Default)]
pub struct RuleFilter {
    pub from: Option<String>,
    pub status: Option<RuleStatus>,
    pub origin: Option<String>,
}

const RULE_COLUMNS: &str = "id, from_id, to_id, level, ratio, unit_from, unit_to, max_share, roles,
     courses, excluded_techniques, confidence, consequence, adjustments, origin, status, note,
     updated_at";

fn rule_row(r: &Row<'_>) -> rusqlite::Result<RuleRow> {
    let roles: Option<String> = r.get(8)?;
    let courses: Option<String> = r.get(9)?;
    let excluded: Option<String> = r.get(10)?;
    let status: String = r.get(15)?;
    Ok(RuleRow {
        rule: Rule {
            id: r.get(0)?,
            from_id: r.get(1)?,
            to_id: r.get(2)?,
            level: r.get::<_, i64>(3)? as u8,
            ratio: r.get(4)?,
            unit_from: r.get(5)?,
            unit_to: r.get(6)?,
            max_share: r.get(7)?,
            roles: roles.and_then(|s| serde_json::from_str(&s).ok()),
            courses: courses.and_then(|s| serde_json::from_str(&s).ok()),
            excluded_techniques: excluded
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default(),
            confidence: r.get(11)?,
            consequence: r.get(12)?,
            adjustments: r.get(13)?,
        },
        origin: r.get(14)?,
        status: RuleStatus::parse(&status).unwrap_or(RuleStatus::Proposed),
        note: r.get(16)?,
        updated_at: r.get(17)?,
    })
}

/// JSON text of an optional list, normalized so the UNIQUE key is stable.
fn json_opt<T: Serialize + Ord + Clone>(v: &Option<Vec<T>>) -> Result<Option<String>> {
    Ok(match v {
        None => None,
        Some(list) if list.is_empty() => None,
        Some(list) => {
            let mut l = list.clone();
            l.sort();
            l.dedup();
            Some(serde_json::to_string(&l)?)
        }
    })
}

impl Catalog {
    /// Insert or replace a rule identified by (from, to, roles, courses).
    /// `overwrite = false` keeps an existing rule untouched (LLM proposals
    /// never override a review). Returns the id and whether it was written.
    pub fn upsert_rule(&self, row: &RuleRow, overwrite: bool) -> Result<(i64, bool)> {
        let r = &row.rule;
        if r.from_id == r.to_id {
            bail!("règle `{}` → `{}` : même ingrédient", r.from_id, r.to_id);
        }
        if !(r.ratio.is_finite() && r.ratio > 0.0) {
            bail!("règle `{}` → `{}` : ratio invalide", r.from_id, r.to_id);
        }
        let roles = json_opt(&r.roles)?;
        let courses = json_opt(&r.courses)?;
        let mut excluded = r.excluded_techniques.clone();
        excluded.sort();
        excluded.dedup();
        let excluded = serde_json::to_string(&excluded)?;
        let conn = self.conn();
        let existing: Option<i64> = conn
            .query_row(
                "SELECT id FROM substitutions WHERE from_id = ?1 AND to_id = ?2
                 AND roles IS ?3 AND courses IS ?4",
                params![r.from_id, r.to_id, roles, courses],
                |x| x.get(0),
            )
            .optional()?;
        let id = match existing {
            Some(id) if !overwrite => return Ok((id, false)),
            Some(id) => {
                conn.execute(
                    "UPDATE substitutions SET level = ?2, ratio = ?3, unit_from = ?4, unit_to = ?5,
                       max_share = ?6, excluded_techniques = ?7, confidence = ?8, consequence = ?9,
                       adjustments = ?10, origin = ?11, status = ?12, note = ?13,
                       updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
                     WHERE id = ?1",
                    params![
                        id,
                        r.level as i64,
                        r.ratio,
                        r.unit_from,
                        r.unit_to,
                        r.max_share,
                        excluded,
                        r.confidence.clamp(0.0, 1.0),
                        r.consequence,
                        r.adjustments,
                        row.origin,
                        row.status.as_str(),
                        row.note
                    ],
                )?;
                id
            }
            None => {
                // (NULL never collides in a SQLite UNIQUE index: the lookup
                // above with `IS` is what prevents duplicates.)
                conn.execute(
                    "INSERT INTO substitutions (from_id, to_id, level, ratio, unit_from, unit_to,
                       max_share, roles, courses, excluded_techniques, confidence, consequence,
                       adjustments, origin, status, note)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
                    params![
                        r.from_id,
                        r.to_id,
                        r.level as i64,
                        r.ratio,
                        r.unit_from,
                        r.unit_to,
                        r.max_share,
                        roles,
                        courses,
                        excluded,
                        r.confidence.clamp(0.0, 1.0),
                        r.consequence,
                        r.adjustments,
                        row.origin,
                        row.status.as_str(),
                        row.note
                    ],
                )?;
                conn.last_insert_rowid()
            }
        };
        Ok((id, true))
    }

    pub fn rules(&self, f: &RuleFilter) -> Result<Vec<RuleRow>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(&format!(
            "SELECT {RULE_COLUMNS} FROM substitutions
             WHERE (?1 IS NULL OR from_id = ?1) AND (?2 IS NULL OR status = ?2)
               AND (?3 IS NULL OR origin = ?3)
             ORDER BY from_id, confidence DESC, to_id"
        ))?;
        let rows = stmt.query_map(
            params![f.from, f.status.map(|s| s.as_str()), f.origin],
            rule_row,
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn rule(&self, id: i64) -> Result<Option<RuleRow>> {
        Ok(self
            .conn()
            .query_row(
                &format!("SELECT {RULE_COLUMNS} FROM substitutions WHERE id = ?1"),
                [id],
                rule_row,
            )
            .optional()?)
    }

    /// Review decision: new status and possibly edited fields.
    pub fn update_rule(&self, id: i64, row: &RuleRow) -> Result<()> {
        let r = &row.rule;
        let n = self.conn().execute(
            "UPDATE substitutions SET to_id = ?2, level = ?3, ratio = ?4, unit_from = ?5,
               unit_to = ?6, max_share = ?7, roles = ?8, courses = ?9, excluded_techniques = ?10,
               confidence = ?11, consequence = ?12, adjustments = ?13, status = ?14, note = ?15,
               updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
             WHERE id = ?1",
            params![
                id,
                r.to_id,
                r.level as i64,
                r.ratio,
                r.unit_from,
                r.unit_to,
                r.max_share,
                json_opt(&r.roles)?,
                json_opt(&r.courses)?,
                serde_json::to_string(&r.excluded_techniques)?,
                r.confidence.clamp(0.0, 1.0),
                r.consequence,
                r.adjustments,
                row.status.as_str(),
                row.note
            ],
        )?;
        if n == 0 {
            bail!("règle {id} introuvable");
        }
        Ok(())
    }

    pub fn rule_counts(&self) -> Result<Vec<(String, String, u64)>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT origin, status, COUNT(*) FROM substitutions GROUP BY 1, 2 ORDER BY 1, 2",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? as u64)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn ingredient_exists(&self, id: &str) -> Result<bool> {
        Ok(self
            .conn()
            .query_row("SELECT 1 FROM ingredients WHERE id = ?1", [id], |_| Ok(()))
            .optional()?
            .is_some())
    }

    /// Everything the substitution engine needs: approved rules and the
    /// dictionary with allergens (stored ∪ deduced from name and category).
    pub fn knowledge(&self) -> Result<Knowledge> {
        let rules: Vec<Rule> = self
            .rules(&RuleFilter {
                status: Some(RuleStatus::Approved),
                ..Default::default()
            })?
            .into_iter()
            .map(|r| r.rule)
            .collect();
        let conn = self.conn();
        let mut stmt =
            conn.prepare("SELECT id, name, category, parent_id, allergens FROM ingredients")?;
        let ingredients: HashMap<String, IngredientInfo> = stmt
            .query_map([], |r| {
                let name: String = r.get(1)?;
                let category: Option<String> = r.get(2)?;
                let mut allergens = obvious_allergens(&name, category.as_deref());
                allergens.extend(
                    json_list(r.get(4)?)
                        .iter()
                        .filter_map(|a| Allergen::parse(a)),
                );
                Ok((
                    r.get::<_, String>(0)?,
                    IngredientInfo {
                        name,
                        category,
                        parent_id: r.get(3)?,
                        allergens,
                    },
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Knowledge::new(rules, ingredients))
    }

    /// Most used ingredients without any rule yet (whatever its status:
    /// rejected proposals are not proposed again).
    pub fn proposal_subjects(&self, limit: usize, min_recipes: u64) -> Result<Vec<ProposalSubject>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT i.id, i.name, i.category, COUNT(*) AS n FROM ingredients i
             JOIN recipe_ingredients ri ON ri.ingredient_id = i.id
             JOIN recipes r ON r.id = ri.recipe_id AND r.deleted = 0
             WHERE NOT EXISTS (SELECT 1 FROM substitutions s WHERE s.from_id = i.id)
               AND i.substitutes_checked = 0
             GROUP BY i.id HAVING n >= ?2 ORDER BY n DESC, i.id LIMIT ?1",
        )?;
        let heads: Vec<(String, String, Option<String>, i64)> = stmt
            .query_map(params![limit as i64, min_recipes as i64], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let mut roles = conn.prepare(
            "SELECT ri.role, COUNT(*) FROM recipe_ingredients ri
             WHERE ri.ingredient_id = ?1 AND ri.role IS NOT NULL GROUP BY 1 ORDER BY 2 DESC LIMIT 4",
        )?;
        let mut courses = conn.prepare(
            "SELECT r.course, COUNT(*) FROM recipe_ingredients ri JOIN recipes r ON r.id = ri.recipe_id
             WHERE ri.ingredient_id = ?1 AND r.course IS NOT NULL GROUP BY 1 ORDER BY 2 DESC LIMIT 4",
        )?;
        let mut out = Vec::new();
        for (id, name, category, n) in heads {
            let count = |stmt: &mut rusqlite::Statement<'_>| -> Result<Vec<(String, u64)>> {
                Ok(stmt
                    .query_map([&id], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as u64)))?
                    .collect::<rusqlite::Result<_>>()?)
            };
            out.push(ProposalSubject {
                roles: count(&mut roles)?,
                courses: count(&mut courses)?,
                id: id.clone(),
                name,
                category,
                recipes: n as u64,
            });
        }
        Ok(out)
    }

    pub fn mark_substitutes_checked(&self, id: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE ingredients SET substitutes_checked = 1 WHERE id = ?1",
            [id],
        )?;
        Ok(())
    }

    /// Ingredients whose allergens were never checked by the LLM, most used first.
    pub fn allergens_unchecked(&self, limit: usize) -> Result<Vec<(String, String, Option<String>)>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT i.id, i.name, i.category FROM ingredients i WHERE i.allergens_checked = 0
             ORDER BY (SELECT COUNT(*) FROM recipe_ingredients ri WHERE ri.ingredient_id = i.id) DESC,
                      i.id
             LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit as i64], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Ask the LLM again for every ingredient (after a prompt change).
    pub fn reset_allergens(&self) -> Result<usize> {
        Ok(self
            .conn()
            .execute("UPDATE ingredients SET allergens_checked = 0", [])?)
    }

    pub fn set_allergens(&self, id: &str, allergens: &BTreeSet<Allergen>) -> Result<()> {
        let list: Vec<&str> = allergens.iter().map(|a| a.as_str()).collect();
        self.conn().execute(
            "UPDATE ingredients SET allergens = ?2, allergens_checked = 1 WHERE id = ?1",
            params![id, serde_json::to_string(&list)?],
        )?;
        Ok(())
    }

    /// A few published recipes using an ingredient, with its role there.
    pub fn recipes_using(
        &self,
        ingredient_id: &str,
        limit: usize,
    ) -> Result<Vec<RecipeUse>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT r.id, r.title, r.course, ri.role FROM recipe_ingredients ri
             JOIN recipes r ON r.id = ri.recipe_id AND r.deleted = 0
             WHERE ri.ingredient_id = ?1 ORDER BY r.quality DESC, r.id LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![ingredient_id, limit as i64], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// How many recipes use each ingredient (for the review page).
    pub fn usage_counts(&self) -> Result<HashMap<String, u64>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT ingredient_id, COUNT(*) FROM recipe_ingredients GROUP BY ingredient_id",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as u64)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Share of published recipe ingredients with a role (8.1 target: > 90 %).
    pub fn role_coverage(&self) -> Result<(u64, u64)> {
        let conn = self.conn();
        Ok(conn.query_row(
            "SELECT COUNT(role), COUNT(*) FROM recipe_ingredients ri
             JOIN recipes r ON r.id = ri.recipe_id AND r.deleted = 0",
            [],
            |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, i64>(1)? as u64)),
        )?)
    }
}
