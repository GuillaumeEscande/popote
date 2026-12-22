//! The published catalog: the SQLite file served by the API and embedded in
//! the mobile app. It only contains clean data (no raw documents), and is
//! written exclusively by the `resolve` and `publish` stages.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use anyhow::{Context, Result};
use popote_core::text::{ingredient_key, normalize, singularize_fr, slugify};
use rusqlite::{Connection, OptionalExtension, params};

pub mod snapshot;
pub mod substitutions;

pub use snapshot::{
    BrowsePage, BrowseQuery, Count, DictionaryEntry, Facet, Facets, RecipeCard, SNAPSHOT_VERSION, Sort,
};
pub use substitutions::{ProposalSubject, RuleFilter, RuleRow, RuleStatus};

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);

CREATE TABLE IF NOT EXISTS recipes (
  id            TEXT PRIMARY KEY,       -- slug
  item_key      TEXT UNIQUE NOT NULL,   -- "<source>:<external_id>", stable across re-runs
  title         TEXT NOT NULL,
  title_norm    TEXT NOT NULL,
  description   TEXT,
  cook          TEXT NOT NULL,          -- source of truth, Cooklang
  servings      INTEGER,
  prep_min      INTEGER,
  cook_min      INTEGER,
  difficulty    TEXT,
  course        TEXT,
  quality       REAL NOT NULL,
  author        TEXT,
  source        TEXT NOT NULL,
  source_url    TEXT,
  license       TEXT NOT NULL,
  attribution   TEXT,
  version       INTEGER NOT NULL,
  deleted       INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS recipes_title_norm ON recipes(title_norm);

CREATE TABLE IF NOT EXISTS ingredients (
  id           TEXT PRIMARY KEY,
  name         TEXT NOT NULL,
  category     TEXT,
  parent_id    TEXT REFERENCES ingredients(id),
  is_pantry    INTEGER NOT NULL DEFAULT 0,
  needs_review INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS ingredient_aliases (
  alias         TEXT PRIMARY KEY,
  ingredient_id TEXT NOT NULL REFERENCES ingredients(id)
);

CREATE TABLE IF NOT EXISTS recipe_ingredients (
  recipe_id     TEXT NOT NULL REFERENCES recipes(id),
  ingredient_id TEXT NOT NULL REFERENCES ingredients(id),
  quantity      REAL,
  unit          TEXT,
  optional      INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (recipe_id, ingredient_id)
);
CREATE INDEX IF NOT EXISTS idx_ri_ingredient ON recipe_ingredients(ingredient_id);

CREATE TABLE IF NOT EXISTS recipe_tags (
  recipe_id TEXT NOT NULL, tag TEXT NOT NULL, PRIMARY KEY (recipe_id, tag)
);

-- Phase 8: ingredient alternatives. Only `approved` rules reach the snapshot.
CREATE TABLE IF NOT EXISTS substitutions (
  id                  INTEGER PRIMARY KEY,
  from_id             TEXT NOT NULL,
  to_id               TEXT NOT NULL,
  level               INTEGER NOT NULL,           -- 1 = always, 2 = contextual
  ratio               REAL NOT NULL DEFAULT 1,    -- quantity of `to` for 1 of `from`
  unit_from           TEXT,
  unit_to             TEXT,
  max_share           REAL,                       -- part of `from` replaceable
  roles               TEXT,                       -- JSON array, NULL = all
  courses             TEXT,                       -- JSON array, NULL = all
  excluded_techniques TEXT NOT NULL DEFAULT '[]', -- JSON array
  confidence          REAL NOT NULL,
  consequence         TEXT,
  adjustments         TEXT,
  origin              TEXT NOT NULL,              -- manual | llm
  status              TEXT NOT NULL,              -- proposed | approved | rejected
  note                TEXT,                       -- reviewer or model comment
  updated_at          TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  UNIQUE (from_id, to_id, roles, courses)
);
CREATE INDEX IF NOT EXISTS idx_subst_from ON substitutions(from_id, status);

CREATE VIRTUAL TABLE IF NOT EXISTS recipes_fts USING fts5(
  recipe_id UNINDEXED, title, ingredients, tags,
  tokenize = 'unicode61 remove_diacritics 2'
);
"#;

pub struct Catalog {
    conn: Mutex<Connection>,
}

#[derive(Debug, Clone)]
pub struct PublishInput {
    pub item_key: String,
    pub title: String,
    pub description: Option<String>,
    pub cook: String,
    pub servings: Option<u32>,
    pub prep_min: Option<u32>,
    pub cook_min: Option<u32>,
    pub difficulty: String,
    pub course: String,
    pub quality: f64,
    pub author: Option<String>,
    pub source: String,
    pub source_url: Option<String>,
    pub license: String,
    pub attribution: Option<String>,
    pub tags: Vec<String>,
    /// Techniques found by `annotate` (caramel, pâte feuilletée…).
    pub techniques: Vec<String>,
    pub ingredients: Vec<PublishIngredient>,
}

#[derive(Debug, Clone)]
pub struct PublishIngredient {
    pub ingredient_id: String,
    pub name: String,
    pub quantity: Option<f64>,
    pub unit: Option<String>,
    pub optional: bool,
    /// Role in the recipe (`annotate`), e.g. "sucrant".
    pub role: Option<String>,
    /// Name of the ingredient in the `.cook` text (`@name{…}`), to adapt it.
    pub cook_name: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RecipeSummary {
    pub id: String,
    pub title: String,
    pub source: String,
    pub quality: f64,
    pub course: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RecipeFull {
    pub id: String,
    pub item_key: String,
    pub title: String,
    pub description: Option<String>,
    pub cook: String,
    pub servings: Option<u32>,
    pub prep_min: Option<u32>,
    pub cook_min: Option<u32>,
    pub difficulty: Option<String>,
    pub author: Option<String>,
    pub attribution: Option<String>,
    pub tags: Vec<String>,
    pub source: String,
    pub source_url: Option<String>,
    pub license: String,
    pub quality: f64,
    pub course: Option<String>,
    pub techniques: Vec<String>,
    pub ingredients: Vec<RecipeIngredientRow>,
}

#[derive(Debug, Clone)]
pub struct RecipeIngredientRow {
    pub id: String,
    pub name: String,
    pub quantity: Option<f64>,
    pub unit: Option<String>,
    pub optional: bool,
    pub pantry: bool,
    pub role: Option<String>,
    pub cook_names: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct IngredientRow {
    pub id: String,
    pub name: String,
    pub category: Option<String>,
    pub parent_id: Option<String>,
    pub is_pantry: bool,
    pub needs_review: bool,
    pub recipes: u64,
}

#[derive(Debug, Clone, Default)]
pub struct CatalogStats {
    pub recipes: u64,
    pub ingredients: u64,
    pub ingredients_to_review: u64,
    pub by_source: Vec<(String, u64)>,
    pub version: i64,
}

impl Catalog {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let conn =
            Connection::open(path).with_context(|| format!("open catalog {}", path.display()))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.busy_timeout(std::time::Duration::from_secs(30))?;
        conn.execute_batch(SCHEMA)?;
        migrate(&conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn conn(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().expect("catalog mutex poisoned")
    }

    /// Declare pantry ingredients (always available, ignored when matching).
    pub fn seed_pantry(&self, names: &[String]) -> Result<()> {
        for name in names {
            let (id, _) = self.resolve_ingredient(name, name, false)?;
            self.conn().execute(
                "UPDATE ingredients SET is_pantry = 1, needs_review = 0 WHERE id = ?1",
                [&id],
            )?;
        }
        Ok(())
    }

    /// Find or create the dictionary entry for a canonical ingredient name.
    /// Unknown ingredients are created and flagged `needs_review`.
    pub fn resolve_ingredient(
        &self,
        canonical: &str,
        display: &str,
        flag_new: bool,
    ) -> Result<(String, bool)> {
        let conn = self.conn();
        let keys = alias_keys(canonical, display);
        for key in &keys {
            if let Some(id) = conn
                .query_row(
                    "SELECT ingredient_id FROM ingredient_aliases WHERE alias = ?1",
                    [key],
                    |r| r.get::<_, String>(0),
                )
                .optional()?
            {
                add_aliases(&conn, &id, &keys)?;
                return Ok((id, false));
            }
        }
        let key = ingredient_key(canonical);
        let key = if key.is_empty() {
            normalize(canonical)
        } else {
            key
        };
        let id = slugify(&singularize_words(&key));
        anyhow::ensure!(!id.is_empty(), "empty ingredient id for {canonical:?}");
        let created = conn.execute(
            "INSERT OR IGNORE INTO ingredients (id, name, needs_review) VALUES (?1, ?2, ?3)",
            params![id, display_name(canonical, &key), flag_new as i64],
        )? == 1;
        add_aliases(&conn, &id, &keys)?;
        Ok((id, created))
    }

    /// Resolve free text typed by a user (`"oeufs"`) to an ingredient id.
    pub fn lookup_ingredient(&self, text: &str) -> Result<Option<String>> {
        let conn = self.conn();
        for key in alias_keys(text, text) {
            if let Some(id) = conn
                .query_row(
                    "SELECT ingredient_id FROM ingredient_aliases WHERE alias = ?1",
                    [&key],
                    |r| r.get::<_, String>(0),
                )
                .optional()?
            {
                return Ok(Some(id));
            }
        }
        Ok(None)
    }

    /// Resolve user input to a *family* of ingredients: the exact match plus
    /// its varieties (`jambon` → `jambon`, `jambon-cru`, `jambon-blanc`), and
    /// the declared children (`parent_id`).
    pub fn lookup_family(&self, text: &str) -> Result<Vec<String>> {
        let exact = self.lookup_ingredient(text)?;
        let base = match &exact {
            Some(id) => id.clone(),
            None => slugify(&singularize_words(&ingredient_key(text))),
        };
        self.family_of(&base)
    }

    /// Family of an ingredient id: itself and its varieties.
    pub fn family_of(&self, base: &str) -> Result<Vec<String>> {
        if base.is_empty() {
            return Ok(vec![]);
        }
        // The ingredient and all its descendants (`fromage` → `emmental`…).
        // The name prefix (`fromage-…`) only counts for ingredients not yet
        // classified: once classified, the hierarchy decides (`lait-de-coco`
        // is not `lait`, `fromage-blanc` is not `fromage`).
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "WITH RECURSIVE family(id, depth) AS (
               SELECT id, 0 FROM ingredients
                WHERE id = ?1 OR (id LIKE ?2 ESCAPE '\\' AND category IS NULL)
               UNION
               SELECT i.id, f.depth + 1 FROM ingredients i JOIN family f ON i.parent_id = f.id
                WHERE f.depth < 6
             )
             SELECT DISTINCT id FROM family ORDER BY id",
        )?;
        let prefix = format!("{}-%", base.replace('_', "\\_"));
        let ids = stmt
            .query_map(params![base, prefix], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(ids)
    }

    /// Existing recipe with the same normalized title and a similar
    /// ingredient set (Jaccard ≥ 0.6), other than `item_key`.
    pub fn find_duplicate(
        &self,
        item_key: &str,
        title: &str,
        ingredient_ids: &BTreeSet<String>,
    ) -> Result<Option<String>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id FROM recipes WHERE title_norm = ?1 AND item_key <> ?2 AND deleted = 0",
        )?;
        let ids: Vec<String> = stmt
            .query_map(params![normalize(title), item_key], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for id in ids {
            let mut s =
                conn.prepare("SELECT ingredient_id FROM recipe_ingredients WHERE recipe_id = ?1")?;
            let other: BTreeSet<String> = s
                .query_map([&id], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            let inter = other.intersection(ingredient_ids).count() as f64;
            let union = other.union(ingredient_ids).count().max(1) as f64;
            if inter / union >= 0.6 {
                return Ok(Some(id));
            }
        }
        Ok(None)
    }

    /// Insert or update a recipe. The recipe id (slug) is stable for a given
    /// `item_key`. Returns `(recipe_id, catalog_version)`.
    pub fn publish(&self, r: &PublishInput) -> Result<(String, i64)> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let version = bump_version(&tx)?;

        let existing: Option<String> = tx
            .query_row(
                "SELECT id FROM recipes WHERE item_key = ?1",
                [&r.item_key],
                |row| row.get(0),
            )
            .optional()?;
        let id = match existing {
            Some(id) => id,
            None => {
                let base = slugify(&r.title);
                let base = if base.is_empty() {
                    "recette".to_string()
                } else {
                    base
                };
                let mut candidate = base.clone();
                let mut n = 2;
                while tx
                    .query_row("SELECT 1 FROM recipes WHERE id = ?1", [&candidate], |_| {
                        Ok(())
                    })
                    .optional()?
                    .is_some()
                {
                    candidate = format!("{base}-{n}");
                    n += 1;
                }
                candidate
            }
        };

        tx.execute(
            "INSERT INTO recipes (id, item_key, title, title_norm, description, cook, servings,
               prep_min, cook_min, difficulty, course, quality, author, source, source_url,
               license, attribution, version, deleted, techniques)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, 0, ?19)
             ON CONFLICT(id) DO UPDATE SET title = excluded.title, title_norm = excluded.title_norm,
               description = excluded.description, cook = excluded.cook,
               servings = excluded.servings, prep_min = excluded.prep_min,
               cook_min = excluded.cook_min, difficulty = excluded.difficulty,
               course = excluded.course, quality = excluded.quality, author = excluded.author,
               source = excluded.source, source_url = excluded.source_url,
               license = excluded.license, attribution = excluded.attribution,
               version = excluded.version, deleted = 0, techniques = excluded.techniques",
            params![
                id,
                r.item_key,
                r.title,
                normalize(&r.title),
                r.description,
                r.cook,
                r.servings,
                r.prep_min,
                r.cook_min,
                r.difficulty,
                r.course,
                r.quality,
                r.author,
                r.source,
                r.source_url,
                r.license,
                r.attribution,
                version,
                serde_json::to_string(&r.techniques)?
            ],
        )?;

        tx.execute("DELETE FROM recipe_ingredients WHERE recipe_id = ?1", [&id])?;
        tx.execute("DELETE FROM recipe_tags WHERE recipe_id = ?1", [&id])?;
        tx.execute("DELETE FROM recipes_fts WHERE recipe_id = ?1", [&id])?;
        {
            // The same ingredient can appear twice (e.g. sugar for the dough
            // and for the cream): quantities with the same unit are summed,
            // the first role is kept, every `.cook` name is remembered.
            let mut merged: Vec<(PublishIngredient, Vec<String>)> = Vec::new();
            for i in &r.ingredients {
                match merged.iter_mut().find(|(m, _)| m.ingredient_id == i.ingredient_id) {
                    Some((m, names)) => {
                        if m.unit == i.unit {
                            m.quantity = match (m.quantity, i.quantity) {
                                (None, None) => None,
                                (a, b) => Some(a.unwrap_or(0.0) + b.unwrap_or(0.0)),
                            };
                        }
                        m.optional &= i.optional;
                        if m.role.is_none() {
                            m.role = i.role.clone();
                        }
                        if let Some(n) = &i.cook_name
                            && !names.contains(n)
                        {
                            names.push(n.clone());
                        }
                    }
                    None => merged.push((i.clone(), i.cook_name.iter().cloned().collect())),
                }
            }
            let mut ins = tx.prepare(
                "INSERT INTO recipe_ingredients
                   (recipe_id, ingredient_id, quantity, unit, optional, role, cook_names)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            for (i, names) in &merged {
                ins.execute(params![
                    id,
                    i.ingredient_id,
                    i.quantity,
                    i.unit,
                    i.optional as i64,
                    i.role,
                    serde_json::to_string(names)?
                ])?;
            }
            let mut tag = tx.prepare("INSERT OR IGNORE INTO recipe_tags VALUES (?1, ?2)")?;
            for t in &r.tags {
                tag.execute(params![id, t.to_lowercase()])?;
            }
        }
        let names: Vec<&str> = r.ingredients.iter().map(|i| i.name.as_str()).collect();
        tx.execute(
            "INSERT INTO recipes_fts (recipe_id, title, ingredients, tags) VALUES (?1, ?2, ?3, ?4)",
            params![id, r.title, names.join(" "), r.tags.join(" ")],
        )?;
        tx.commit()?;
        Ok((id, version))
    }

    /// Withdraw the recipe published for `item_key`, if any. The row stays as
    /// a tombstone (`deleted = 1`, new version) so that deltas can announce
    /// the removal and the id is found again if the item is republished.
    /// Returns the recipe id when something was actually withdrawn.
    pub fn unpublish(&self, item_key: &str) -> Result<Option<String>> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let id: Option<String> = tx
            .query_row(
                "SELECT id FROM recipes WHERE item_key = ?1 AND deleted = 0",
                [item_key],
                |r| r.get(0),
            )
            .optional()?;
        let Some(id) = id else {
            return Ok(None);
        };
        let version = bump_version(&tx)?;
        tx.execute(
            "UPDATE recipes SET deleted = 1, version = ?2 WHERE id = ?1",
            params![id, version],
        )?;
        for table in ["recipe_ingredients", "recipe_tags", "recipes_fts"] {
            tx.execute(&format!("DELETE FROM {table} WHERE recipe_id = ?1"), [&id])?;
        }
        tx.commit()?;
        Ok(Some(id))
    }

    pub fn stats(&self) -> Result<CatalogStats> {
        let conn = self.conn();
        let count = |sql: &str| -> Result<u64> {
            Ok(conn.query_row(sql, [], |r| r.get::<_, i64>(0))? as u64)
        };
        let mut stmt = conn.prepare(
            "SELECT source, COUNT(*) FROM recipes WHERE deleted = 0 GROUP BY source ORDER BY 2 DESC",
        )?;
        let by_source = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as u64)))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(CatalogStats {
            recipes: count("SELECT COUNT(*) FROM recipes WHERE deleted = 0")?,
            ingredients: count("SELECT COUNT(*) FROM ingredients")?,
            ingredients_to_review: count(
                "SELECT COUNT(*) FROM ingredients WHERE needs_review = 1",
            )?,
            by_source,
            version: conn
                .query_row("SELECT value FROM meta WHERE key = 'version'", [], |r| {
                    r.get::<_, String>(0)
                })
                .optional()?
                .and_then(|v| v.parse().ok())
                .unwrap_or(0),
        })
    }

    pub fn recipe(&self, id: &str) -> Result<Option<RecipeFull>> {
        let conn = self.conn();
        let base = conn
            .query_row(
                "SELECT id, title, cook, source, source_url, license, quality, item_key, course,
                        techniques, description, servings, prep_min, cook_min, difficulty, author,
                        attribution
                 FROM recipes
                 WHERE (id = ?1 OR item_key = ?1) AND deleted = 0",
                [id],
                |r| {
                    Ok(RecipeFull {
                        id: r.get(0)?,
                        title: r.get(1)?,
                        cook: r.get(2)?,
                        source: r.get(3)?,
                        source_url: r.get(4)?,
                        license: r.get(5)?,
                        quality: r.get(6)?,
                        item_key: r.get(7)?,
                        course: r.get(8)?,
                        techniques: json_list(r.get::<_, Option<String>>(9)?),
                        description: r.get(10)?,
                        servings: r.get(11)?,
                        prep_min: r.get(12)?,
                        cook_min: r.get(13)?,
                        difficulty: r.get(14)?,
                        author: r.get(15)?,
                        attribution: r.get(16)?,
                        tags: vec![],
                        ingredients: vec![],
                    })
                },
            )
            .optional()?;
        let Some(mut full) = base else {
            return Ok(None);
        };
        let pantry = pantry_ids(&conn)?;
        let mut stmt = conn.prepare(
            "SELECT i.id, i.name, ri.quantity, ri.unit, ri.optional, ri.role, ri.cook_names
             FROM recipe_ingredients ri
             JOIN ingredients i ON i.id = ri.ingredient_id WHERE ri.recipe_id = ?1
             ORDER BY ri.rowid",
        )?;
        full.ingredients = stmt
            .query_map([&full.id], |r| {
                let id: String = r.get(0)?;
                Ok(RecipeIngredientRow {
                    pantry: pantry.contains(&id),
                    id,
                    name: r.get(1)?,
                    quantity: r.get(2)?,
                    unit: r.get(3)?,
                    optional: r.get::<_, i64>(4)? != 0,
                    role: r.get(5)?,
                    cook_names: json_list(r.get::<_, Option<String>>(6)?),
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        full.tags = conn
            .prepare("SELECT tag FROM recipe_tags WHERE recipe_id = ?1 ORDER BY tag")?
            .query_map([&full.id], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Some(full))
    }

    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<RecipeSummary>> {
        let conn = self.conn();
        // Quote each term so FTS5 syntax characters are inert.
        let fts: String = query
            .split_whitespace()
            .map(|t| format!("\"{}\"*", t.replace('"', "")))
            .collect::<Vec<_>>()
            .join(" ");
        let mut stmt = conn.prepare(
            "SELECT r.id, r.title, r.source, r.quality, r.course FROM recipes_fts f
             JOIN recipes r ON r.id = f.recipe_id
             WHERE recipes_fts MATCH ?1 AND r.deleted = 0 ORDER BY bm25(recipes_fts) LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![fts, limit as i64], summary_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn list(&self, limit: usize) -> Result<Vec<RecipeSummary>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id, title, source, quality, course FROM recipes WHERE deleted = 0
             ORDER BY quality DESC, id LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit as i64], summary_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Candidates for the dice: recipes sharing at least one ingredient.
    pub fn candidates(
        &self,
        ingredient_ids: &BTreeSet<String>,
    ) -> Result<Vec<popote_core::roll::Candidate>> {
        use popote_core::roll::{Candidate, CandidateIngredient};
        let conn = self.conn();
        let placeholders = vec!["?"; ingredient_ids.len()].join(",");
        let sql = format!(
            "SELECT DISTINCT r.id, r.title, r.quality, r.course, r.techniques FROM recipes r
             JOIN recipe_ingredients ri ON ri.recipe_id = r.id
             WHERE r.deleted = 0 AND ri.ingredient_id IN ({placeholders})"
        );
        let mut stmt = conn.prepare(&sql)?;
        type Head = (String, String, f64, Option<String>, Option<String>);
        let heads: Vec<Head> = stmt
            .query_map(rusqlite::params_from_iter(ingredient_ids.iter()), |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let mut ing = conn.prepare(
            "SELECT ingredient_id, optional, quantity, unit, role FROM recipe_ingredients
             WHERE recipe_id = ?1 ORDER BY ingredient_id",
        )?;
        let mut out = Vec::with_capacity(heads.len());
        for (id, title, quality, course, techniques) in heads {
            let ingredients = ing
                .query_map([&id], |r| {
                    Ok(CandidateIngredient {
                        ingredient_id: r.get(0)?,
                        optional: r.get::<_, i64>(1)? != 0,
                        quantity: r.get(2)?,
                        unit: r.get(3)?,
                        role: r
                            .get::<_, Option<String>>(4)?
                            .and_then(|s| popote_core::Role::parse(&s)),
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
            out.push(Candidate {
                recipe_id: id,
                title,
                quality,
                course,
                techniques: json_list(techniques)
                    .iter()
                    .filter_map(|t| popote_core::Technique::parse(t))
                    .collect(),
                ingredients,
            });
        }
        Ok(out)
    }

    pub fn pantry(&self) -> Result<BTreeSet<String>> {
        pantry_ids(&self.conn())
    }

    pub fn ingredient_name(&self, id: &str) -> Result<String> {
        Ok(self
            .conn()
            .query_row("SELECT name FROM ingredients WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .optional()?
            .unwrap_or_else(|| id.to_string()))
    }

    pub fn ingredients(&self, only_review: bool, limit: usize) -> Result<Vec<IngredientRow>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT i.id, i.name, i.is_pantry, i.needs_review, i.category, i.parent_id,
                    (SELECT COUNT(*) FROM recipe_ingredients ri WHERE ri.ingredient_id = i.id) AS n
             FROM ingredients i WHERE (?1 = 0 OR i.needs_review = 1)
             ORDER BY n DESC, i.id LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![only_review as i64, limit as i64], |r| {
            Ok(IngredientRow {
                id: r.get(0)?,
                name: r.get(1)?,
                is_pantry: r.get::<_, i64>(2)? != 0,
                needs_review: r.get::<_, i64>(3)? != 0,
                category: r.get(4)?,
                parent_id: r.get(5)?,
                recipes: r.get::<_, i64>(6)? as u64,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Merge ingredient `from` into `into`: aliases and recipe links move.
    pub fn merge_ingredient(&self, from: &str, into: &str) -> Result<()> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE ingredient_aliases SET ingredient_id = ?2 WHERE ingredient_id = ?1",
            [from, into],
        )?;
        if from == into {
            anyhow::bail!("`{from}` : même ingrédient");
        }
        tx.execute(
            "INSERT INTO recipe_ingredients
               (recipe_id, ingredient_id, quantity, unit, optional, role, cook_names)
             SELECT recipe_id, ?2, quantity, unit, optional, role, cook_names
             FROM recipe_ingredients
             WHERE ingredient_id = ?1 AND true
             ON CONFLICT(recipe_id, ingredient_id) DO NOTHING",
            [from, into],
        )?;
        // Children and rules follow the merged ingredient.
        tx.execute(
            "UPDATE ingredients SET parent_id = CASE WHEN id = ?2 THEN NULL ELSE ?2 END
             WHERE parent_id = ?1",
            [from, into],
        )?;
        tx.execute(
            "UPDATE OR IGNORE substitutions SET from_id = ?2 WHERE from_id = ?1",
            [from, into],
        )?;
        tx.execute(
            "UPDATE OR IGNORE substitutions SET to_id = ?2 WHERE to_id = ?1",
            [from, into],
        )?;
        tx.execute(
            "DELETE FROM substitutions WHERE from_id = ?1 OR to_id = ?1 OR from_id = to_id",
            [from],
        )?;
        tx.execute(
            "DELETE FROM recipe_ingredients WHERE ingredient_id = ?1",
            [from],
        )?;
        tx.execute(
            "INSERT OR IGNORE INTO ingredient_aliases VALUES (?1, ?2)",
            params![normalize(from), into],
        )?;
        tx.execute("DELETE FROM ingredients WHERE id = ?1", [from])?;
        tx.execute(
            "UPDATE ingredients SET needs_review = 0 WHERE id = ?1",
            [into],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Delete auto-created ingredients no recipe uses any more (after a
    /// re-resolution), with their aliases. Returns the number removed.
    pub fn prune_orphans(&self) -> Result<usize> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let orphan = "SELECT id FROM ingredients i WHERE needs_review = 1 AND is_pantry = 0
                      AND NOT EXISTS (SELECT 1 FROM recipe_ingredients ri WHERE ri.ingredient_id = i.id)
                      AND NOT EXISTS (SELECT 1 FROM ingredients c WHERE c.parent_id = i.id)
                      AND NOT EXISTS (SELECT 1 FROM substitutions s
                                      WHERE s.from_id = i.id OR s.to_id = i.id)";
        tx.execute(
            &format!("DELETE FROM ingredient_aliases WHERE ingredient_id IN ({orphan})"),
            [],
        )?;
        let n = tx.execute(
            &format!("DELETE FROM ingredients WHERE id IN ({orphan})"),
            [],
        )?;
        tx.commit()?;
        Ok(n)
    }

    /// Forget every automatically created ingredient (not reviewed, not in
    /// the pantry) with its aliases and recipe links, before re-resolving all
    /// recipes. Returns the number of ingredients removed.
    pub fn reset_auto_ingredients(&self) -> Result<usize> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let auto = "SELECT id FROM ingredients WHERE needs_review = 1 AND is_pantry = 0";
        tx.execute(
            &format!("DELETE FROM recipe_ingredients WHERE ingredient_id IN ({auto})"),
            [],
        )?;
        tx.execute(
            &format!("DELETE FROM ingredient_aliases WHERE ingredient_id IN ({auto})"),
            [],
        )?;
        tx.execute(
            &format!("UPDATE ingredients SET parent_id = NULL WHERE parent_id IN ({auto})"),
            [],
        )?;
        let n = tx.execute(
            "DELETE FROM ingredients WHERE needs_review = 1 AND is_pantry = 0",
            [],
        )?;
        tx.commit()?;
        Ok(n)
    }

    /// Ingredients without category, most used first.
    pub fn unclassified(&self, limit: usize) -> Result<Vec<(String, String)>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT i.id, i.name FROM ingredients i
             WHERE i.category IS NULL
             ORDER BY (SELECT COUNT(*) FROM recipe_ingredients ri WHERE ri.ingredient_id = i.id) DESC, i.id
             LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit as i64], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Store the category and generic parent of an ingredient. A parent
    /// that would create a cycle is ignored.
    pub fn set_classification(&self, id: &str, category: &str, parent: Option<&str>) -> Result<()> {
        let conn = self.conn();
        let parent = parent.filter(|p| *p != id).filter(|p| {
            // Refuse if `id` is an ancestor of `p`.
            let mut cur = Some(p.to_string());
            for _ in 0..8 {
                match cur {
                    Some(ref c) if c == id => return false,
                    Some(ref c) => {
                        cur = conn
                            .query_row("SELECT parent_id FROM ingredients WHERE id = ?1", [c], |r| r.get(0))
                            .optional()
                            .ok()
                            .flatten()
                            .flatten();
                    }
                    None => break,
                }
            }
            true
        });
        conn.execute(
            "UPDATE ingredients SET category = ?2, parent_id = ?3 WHERE id = ?1",
            params![id, category, parent],
        )?;
        Ok(())
    }

    /// Manual classification: same as `set_classification`, and marks the
    /// ingredient as reviewed so `rebuild` and `classify` keep it.
    pub fn set_reviewed_classification(
        &self,
        id: &str,
        category: &str,
        parent: Option<&str>,
    ) -> Result<()> {
        let exists: bool = self
            .conn()
            .query_row("SELECT 1 FROM ingredients WHERE id = ?1", [id], |_| Ok(true))
            .optional()?
            .unwrap_or(false);
        if !exists {
            anyhow::bail!("ingrédient inconnu : `{id}`");
        }
        if let Some(p) = parent {
            let ok: bool = self
                .conn()
                .query_row("SELECT 1 FROM ingredients WHERE id = ?1", [p], |_| Ok(true))
                .optional()?
                .unwrap_or(false);
            if !ok {
                anyhow::bail!("parent inconnu : `{p}`");
            }
        }
        self.set_classification(id, category, parent)?;
        self.mark_reviewed(id)
    }

    pub fn mark_reviewed(&self, id: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE ingredients SET needs_review = 0 WHERE id = ?1",
            [id],
        )?;
        Ok(())
    }

    /// Plain copy of the catalog.
    pub fn copy_to(&self, out: &Path) -> Result<()> {
        self.conn()
            .execute("VACUUM INTO ?1", [out.to_string_lossy()])?;
        Ok(())
    }

    /// Duplicate recipes until there are about `wanted` of them, with a
    /// slightly different quality each. For load tests only.
    pub fn inflate(&self, wanted: u64) -> Result<u64> {
        let conn = self.conn();
        let live = "SELECT COUNT(*) FROM recipes WHERE deleted = 0";
        let n: i64 = conn.query_row(live, [], |r| r.get(0))?;
        let copies = (wanted as i64 / n.max(1) - 1).max(0);
        conn.execute_batch(&format!(
            "BEGIN;
             CREATE TEMP TABLE c AS WITH RECURSIVE k(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM k WHERE i < {copies})
               SELECT i FROM k WHERE {copies} > 0;
             INSERT INTO recipes (id, item_key, title, title_norm, description, cook, servings, prep_min,
                 cook_min, difficulty, course, quality, author, source, source_url, license, attribution,
                 version, deleted, techniques)
               SELECT id || '-x' || i, item_key || '-x' || i, title, title_norm, description, cook, servings,
                 prep_min, cook_min, difficulty, course, quality * (0.8 + (abs(random()) % 200) / 1000.0),
                 author, source, source_url, license, attribution, version, 0, techniques
               FROM c CROSS JOIN recipes WHERE deleted = 0 AND id NOT GLOB '*-x[0-9]*';
             INSERT INTO recipe_ingredients (recipe_id, ingredient_id, quantity, unit, optional, role, cook_names)
               SELECT recipe_id || '-x' || i, ingredient_id, quantity, unit, optional, role, cook_names
               FROM c CROSS JOIN recipe_ingredients WHERE recipe_id NOT GLOB '*-x[0-9]*';
             INSERT INTO recipe_tags
               SELECT recipe_id || '-x' || i, tag FROM c CROSS JOIN recipe_tags WHERE recipe_id NOT GLOB '*-x[0-9]*';
             INSERT INTO recipes_fts (recipe_id, title, ingredients, tags)
               SELECT recipe_id || '-x' || i, title, ingredients, tags
               FROM c CROSS JOIN (SELECT * FROM recipes_fts) WHERE recipe_id NOT GLOB '*-x[0-9]*';
             DROP TABLE c;
             COMMIT;"
        ))?;
        Ok(conn.query_row(live, [], |r| r.get::<_, i64>(0))? as u64)
    }

    /// Write a compact, standalone copy of the catalog, with the indexes the
    /// API needs (see [`snapshot`]).
    pub fn export(&self, out: &Path) -> Result<()> {
        if out.exists() {
            std::fs::remove_file(out)?;
        }
        if let Some(dir) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)?;
        }
        self.conn()
            .execute("VACUUM INTO ?1", [out.to_string_lossy()])?;
        // Only reviewed, approved rules are published (D12).
        let mut snap = Connection::open(out)?;
        snap.execute("DELETE FROM substitutions WHERE status <> 'approved'", [])?;
        snapshot::build(&mut snap, &self.knowledge()?, &self.pantry()?)
    }
}

/// Next catalog version, inside the caller's transaction.
fn bump_version(tx: &rusqlite::Transaction<'_>) -> Result<i64> {
    let version: i64 = tx
        .query_row("SELECT value FROM meta WHERE key = 'version'", [], |r| {
            r.get::<_, String>(0)
        })
        .optional()?
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
        + 1;
    tx.execute(
        "INSERT INTO meta (key, value) VALUES ('version', ?1)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [version.to_string()],
    )?;
    Ok(version)
}

fn summary_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<RecipeSummary> {
    Ok(RecipeSummary {
        id: r.get(0)?,
        title: r.get(1)?,
        source: r.get(2)?,
        quality: r.get(3)?,
        course: r.get(4)?,
    })
}

/// Varieties of a pantry ingredient (sucre-glace → sucre) are pantry too.
fn pantry_ids(conn: &Connection) -> Result<BTreeSet<String>> {
    let mut stmt = conn.prepare(
        "SELECT id FROM ingredients WHERE is_pantry = 1
         OR parent_id IN (SELECT id FROM ingredients WHERE is_pantry = 1)",
    )?;
    let rows = stmt.query_map([], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn json_list(s: Option<String>) -> Vec<String> {
    s.and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// Columns added after the first release.
fn migrate(conn: &Connection) -> Result<()> {
    let has = |table: &str, col: &str| -> Result<bool> {
        let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
        let cols = stmt
            .query_map([], |r| r.get::<_, String>(1))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(cols.iter().any(|c| c == col))
    };
    for (table, col, ddl) in [
        ("recipes", "techniques", "TEXT"),
        ("recipe_ingredients", "role", "TEXT"),
        ("recipe_ingredients", "cook_names", "TEXT"),
        ("ingredients", "allergens", "TEXT"),
        ("ingredients", "allergens_checked", "INTEGER NOT NULL DEFAULT 0"),
        ("ingredients", "substitutes_checked", "INTEGER NOT NULL DEFAULT 0"),
    ] {
        if !has(table, col)? {
            conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {col} {ddl}"))?;
        }
    }
    Ok(())
}

fn singularize_words(s: &str) -> String {
    s.split(' ')
        .map(singularize_fr)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Accented display name matching the stripped key: keep as many leading
/// words of the canonical name as the key has.
fn display_name(canonical: &str, key: &str) -> String {
    let words = key.split_whitespace().count().max(1);
    canonical
        .trim()
        .to_lowercase()
        .split_whitespace()
        .take(words)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Lookup keys for an ingredient: stripped key (no preparation words, no
/// figures) and its singular form, for the canonical and the display names.
fn alias_keys(canonical: &str, display: &str) -> Vec<String> {
    let mut keys = Vec::new();
    for s in [canonical, display] {
        let n = normalize(s);
        if n.is_empty() {
            continue;
        }
        let k = ingredient_key(s);
        for k in [k.clone(), singularize_words(&k)] {
            if !k.is_empty() && !keys.contains(&k) {
                keys.push(k);
            }
        }
    }
    keys
}

fn add_aliases(conn: &Connection, id: &str, keys: &[String]) -> Result<()> {
    let mut stmt = conn.prepare_cached(
        "INSERT OR IGNORE INTO ingredient_aliases (alias, ingredient_id) VALUES (?1, ?2)",
    )?;
    for k in keys {
        stmt.execute(params![k, id])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_and_publish() {
        let dir = std::env::temp_dir().join(format!("popote-cat-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let c = Catalog::open(dir.join("c.db")).unwrap();
        c.seed_pantry(&["sel".into()]).unwrap();
        let (a, created) = c.resolve_ingredient("oeuf", "œufs", true).unwrap();
        assert_eq!(a, "oeuf");
        assert!(created);
        let (b, created) = c.resolve_ingredient("Œufs", "oeufs", true).unwrap();
        assert_eq!(b, "oeuf");
        assert!(!created);
        assert_eq!(
            c.lookup_ingredient("oeufs").unwrap().as_deref(),
            Some("oeuf")
        );

        let input = PublishInput {
            item_key: "t:1".into(),
            title: "Omelette".into(),
            description: None,
            cook: "@oeuf{3}".into(),
            servings: Some(2),
            prep_min: None,
            cook_min: None,
            difficulty: "facile".into(),
            course: "plat".into(),
            quality: 0.8,
            author: None,
            source: "t".into(),
            source_url: None,
            license: "CC0".into(),
            attribution: None,
            tags: vec![],
            techniques: vec!["sans_cuisson".into()],
            ingredients: vec![
                PublishIngredient {
                    ingredient_id: "oeuf".into(),
                    name: "oeuf".into(),
                    quantity: Some(2.0),
                    unit: None,
                    optional: false,
                    role: Some("principal".into()),
                    cook_name: Some("oeufs".into()),
                },
                PublishIngredient {
                    ingredient_id: "oeuf".into(),
                    name: "oeuf".into(),
                    quantity: Some(1.0),
                    unit: None,
                    optional: false,
                    role: Some("liant".into()),
                    cook_name: Some("jaune d'oeuf".into()),
                },
            ],
        };
        let (id, _) = c.publish(&input).unwrap();
        assert_eq!(id, "omelette");
        let (id2, _) = c.publish(&input).unwrap();
        assert_eq!(id2, "omelette", "stable id on republish");
        let dup = c
            .find_duplicate("t:2", "omelette", &["oeuf".to_string()].into())
            .unwrap();
        assert_eq!(dup.as_deref(), Some("omelette"));
        assert_eq!(c.search("omelet", 5).unwrap().len(), 1);

        // Same ingredient twice: quantities summed, first role, both names.
        let full = c.recipe("omelette").unwrap().unwrap();
        assert_eq!(full.techniques, vec!["sans_cuisson".to_string()]);
        let egg = &full.ingredients[0];
        assert_eq!(egg.quantity, Some(3.0));
        assert_eq!(egg.role.as_deref(), Some("principal"));
        assert_eq!(egg.cook_names, vec!["oeufs".to_string(), "jaune d'oeuf".to_string()]);

        // Rules: a proposal never overrides a reviewed rule; only approved
        // rules reach the knowledge and the snapshot.
        let (tofu, _) = c.resolve_ingredient("tofu soyeux", "tofu soyeux", true).unwrap();
        let rule = |conf: f64| popote_core::substitute::Rule {
            id: 0,
            from_id: "oeuf".into(),
            to_id: tofu.clone(),
            level: 2,
            ratio: 50.0,
            unit_from: None,
            unit_to: Some("g".into()),
            max_share: None,
            roles: Some(vec![popote_core::Role::Liant]),
            courses: None,
            excluded_techniques: vec![],
            confidence: conf,
            consequence: None,
            adjustments: None,
        };
        let row = |conf, status| RuleRow {
            rule: rule(conf),
            origin: "llm".into(),
            status,
            note: None,
            updated_at: None,
        };
        let (id, written) = c.upsert_rule(&row(0.7, RuleStatus::Approved), true).unwrap();
        assert!(written);
        let (id2, written) = c.upsert_rule(&row(0.2, RuleStatus::Proposed), false).unwrap();
        assert_eq!((id2, written), (id, false));
        assert_eq!(c.rule(id).unwrap().unwrap().rule.confidence, 0.7);
        let mut other = row(0.5, RuleStatus::Proposed);
        other.rule.roles = None;
        c.upsert_rule(&other, false).unwrap();
        c.upsert_rule(&other, false).unwrap();
        assert_eq!(c.rules(&Default::default()).unwrap().len(), 2, "no NULL duplicates");
        let k = c.knowledge().unwrap();
        assert_eq!(k.rule_count(), 1);
        assert!(k.allergens("oeuf").contains(&popote_core::substitute::Allergen::Oeuf));
        assert_eq!(c.prune_orphans().unwrap(), 0, "rule targets are kept");
        let snap = dir.join("snap.db");
        c.export(&snap).unwrap();
        let s = Catalog::open(&snap).unwrap();
        assert_eq!(s.rules(&Default::default()).unwrap().len(), 1);

        // Withdrawn: invisible everywhere, then back under the same id.
        assert_eq!(c.unpublish("t:1").unwrap().as_deref(), Some("omelette"));
        assert_eq!(c.unpublish("t:1").unwrap(), None, "already withdrawn");
        assert!(c.recipe("omelette").unwrap().is_none());
        assert!(c.search("omelet", 5).unwrap().is_empty());
        assert!(c.candidates(&["oeuf".to_string()].into()).unwrap().is_empty());
        assert_eq!(c.stats().unwrap().recipes, 0);
        assert_eq!(c.publish(&input).unwrap().0, "omelette");
        assert_eq!(c.stats().unwrap().recipes, 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}
