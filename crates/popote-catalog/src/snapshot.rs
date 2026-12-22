//! The snapshot: the read-only file served by the API.
//!
//! `popote export` copies the catalog and adds tables derived from it, so that
//! the cost of a request barely depends on the number of recipes:
//!
//! * `facts`: one small row per recipe. Recipes are numbered by decreasing
//!   quality, so "best first" is simply the order of the primary key;
//! * `postings` and `tag_postings`: recipes of each ingredient or tag, the
//!   recipes needing the fewest ingredients first;
//! * `dice_cards`: everything the dice needs about a recipe, in one read;
//! * `search_fts`: full text, without accents nor ligatures.
//!
//! A snapshot never changes: a new export replaces the file.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;

use anyhow::{Context, Result, bail};
use popote_core::roll::{Candidate, CandidateIngredient};
use popote_core::substitute::{Diet, Knowledge};
use popote_core::text::{normalize, singularize_fr};
use popote_core::{Role, Technique};
use rusqlite::types::Value as Sql;
use rusqlite::{Connection, OpenFlags, OptionalExtension, params, params_from_iter};
use serde::{Deserialize, Serialize};

use crate::{Catalog, json_list};

/// Layout of the derived tables. The API refuses any other version.
pub const SNAPSHOT_VERSION: i64 = 1;

const SCHEMA: &str = "
CREATE TABLE facts (
  recipe     INTEGER PRIMARY KEY,   -- 1 = best quality
  id         TEXT UNIQUE NOT NULL,
  title      TEXT NOT NULL,
  course     TEXT,
  difficulty TEXT,
  minutes    INTEGER,
  servings   INTEGER,
  source     TEXT NOT NULL,
  required   INTEGER NOT NULL,      -- ingredients neither optional nor in the pantry
  diets      INTEGER NOT NULL       -- bit i: compatible with Diet::ALL[i]
);
CREATE TABLE postings (
  ingredient_id TEXT NOT NULL,
  required      INTEGER NOT NULL,
  recipe        INTEGER NOT NULL,
  diets         INTEGER NOT NULL,
  PRIMARY KEY (ingredient_id, required, recipe)
) WITHOUT ROWID;
CREATE TABLE tag_postings (
  tag TEXT NOT NULL, recipe INTEGER NOT NULL, PRIMARY KEY (tag, recipe)
) WITHOUT ROWID;
CREATE TABLE dice_cards (
  recipe      INTEGER PRIMARY KEY,
  quality     REAL NOT NULL,
  techniques  TEXT,
  ingredients TEXT NOT NULL         -- JSON [[id, optional, quantity, unit, role]…]
);
CREATE TABLE ingredient_usage (ingredient_id TEXT PRIMARY KEY, recipes INTEGER NOT NULL) WITHOUT ROWID;
CREATE VIRTUAL TABLE search_fts USING fts5(
  title, ingredients, tags, content = '', prefix = '2 3', tokenize = 'unicode61 remove_diacritics 2'
);
";

/// `(id, optional, quantity, unit, role)` in `dice_cards.ingredients`.
type CardIngredient = (String, bool, Option<f64>, Option<String>, Option<String>);

/// Bits of `facts.diets` for a set of diets.
pub fn diet_mask(diets: &BTreeSet<Diet>) -> i64 {
    Diet::ALL
        .iter()
        .enumerate()
        .filter(|(_, d)| diets.contains(d))
        .map(|(i, _)| 1 << i)
        .sum()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Facet {
    pub id: String,
    pub count: u64,
}

/// What the catalog contains, computed once by the export.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Facets {
    pub recipes: u64,
    pub ingredients: u64,
    pub courses: Vec<Facet>,
    pub difficulties: Vec<Facet>,
    pub diets: Vec<Facet>,
    pub tags: Vec<Facet>,
    pub sources: Vec<Facet>,
}

/// Add the derived tables to a fresh copy of the catalog.
pub(crate) fn build(
    conn: &mut Connection,
    knowledge: &Knowledge,
    pantry: &BTreeSet<String>,
) -> Result<()> {
    conn.pragma_update(None, "journal_mode", "DELETE")?;
    conn.execute_batch(SCHEMA)?;
    conn.execute_batch(
        "CREATE TEMP TABLE p (ingredient_id TEXT, required INTEGER, recipe INTEGER, diets INTEGER)",
    )?;
    let all_diets = (1i64 << Diet::ALL.len()) - 1;
    // An ingredient whose allergens were never checked is compatible with no
    // diet: a filter must not promise what nobody verified.
    let mut broken: HashMap<String, i64> = HashMap::new();
    {
        let mut stmt = conn.prepare("SELECT id, allergens_checked FROM ingredients")?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let id: String = r.get(0)?;
            let mask = if r.get::<_, i64>(1)? == 0 {
                all_diets
            } else {
                diet_mask(&knowledge.violated_diets(&id, &Diet::ALL.iter().copied().collect()).into_iter().collect())
            };
            broken.insert(id, mask);
        }
    }

    let tx = conn.transaction()?;
    {
        let mut recipes = tx.prepare(
            "SELECT id, title, course, difficulty, prep_min, cook_min, servings, source, quality,
                    techniques
             FROM recipes WHERE deleted = 0 ORDER BY quality DESC, id",
        )?;
        let mut ingredients = tx.prepare(
            "SELECT ingredient_id, optional, quantity, unit, role FROM recipe_ingredients
             WHERE recipe_id = ?1 ORDER BY ingredient_id",
        )?;
        let mut fact = tx.prepare(
            "INSERT INTO facts VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        )?;
        let mut card = tx.prepare("INSERT INTO dice_cards VALUES (?1, ?2, ?3, ?4)")?;
        let mut posting = tx.prepare("INSERT INTO p VALUES (?1, ?2, ?3, ?4)")?;
        let mut rows = recipes.query([])?;
        let mut recipe = 0i64;
        while let Some(r) = rows.next()? {
            recipe += 1;
            let id: String = r.get(0)?;
            let list: Vec<CardIngredient> = ingredients
                .query_map([&id], |i| {
                    Ok((
                        i.get(0)?,
                        i.get::<_, i64>(1)? != 0,
                        i.get(2)?,
                        i.get(3)?,
                        i.get(4)?,
                    ))
                })?
                .collect::<rusqlite::Result<_>>()?;
            let required = list
                .iter()
                .filter(|i| !i.1 && !pantry.contains(&i.0))
                .count() as i64;
            let bad = list
                .iter()
                .fold(0, |m, i| m | broken.get(&i.0).copied().unwrap_or(all_diets));
            let diets = all_diets & !bad;
            let minutes = match (r.get::<_, Option<i64>>(4)?, r.get::<_, Option<i64>>(5)?) {
                (None, None) => None,
                (a, b) => Some(a.unwrap_or(0) + b.unwrap_or(0)).filter(|m| *m > 0),
            };
            fact.execute(params![
                recipe,
                id,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, Option<String>>(3)?,
                minutes,
                r.get::<_, Option<i64>>(6)?,
                r.get::<_, String>(7)?,
                required,
                diets
            ])?;
            card.execute(params![
                recipe,
                r.get::<_, f64>(8)?,
                r.get::<_, Option<String>>(9)?,
                serde_json::to_string(&list)?
            ])?;
            for i in list.iter().filter(|i| !i.1) {
                posting.execute(params![i.0, required, recipe, diets])?;
            }
        }
    }
    tx.execute_batch(
        "INSERT INTO postings SELECT ingredient_id, required, recipe, diets FROM p ORDER BY 1, 2, 3;
         INSERT INTO tag_postings
           SELECT t.tag, f.recipe FROM recipe_tags t JOIN facts f ON f.id = t.recipe_id ORDER BY 1, 2;
         INSERT INTO ingredient_usage
           SELECT ri.ingredient_id, COUNT(*) FROM recipe_ingredients ri
           JOIN facts f ON f.id = ri.recipe_id GROUP BY 1;",
    )?;
    {
        let mut texts = tx.prepare(
            "SELECT f.recipe, x.title, x.ingredients, x.tags
             FROM recipes_fts x CROSS JOIN facts f ON f.id = x.recipe_id",
        )?;
        let mut ins = tx.prepare(
            "INSERT INTO search_fts (rowid, title, ingredients, tags) VALUES (?1, ?2, ?3, ?4)",
        )?;
        let mut rows = texts.query([])?;
        while let Some(r) = rows.next()? {
            ins.execute(params![
                r.get::<_, i64>(0)?,
                normalize(&r.get::<_, String>(1)?),
                normalize(&r.get::<_, String>(2)?),
                normalize(&r.get::<_, String>(3)?)
            ])?;
        }
    }
    let facets = compute_facets(&tx)?;
    let meta = [
        ("snapshot_version", SNAPSHOT_VERSION.to_string()),
        ("facets", serde_json::to_string(&facets)?),
    ];
    for (k, v) in meta {
        tx.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [k, &v],
        )?;
    }
    tx.execute(
        "INSERT INTO meta (key, value) VALUES ('exported_at', strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [],
    )?;
    // Replaced by the tables above.
    tx.execute_batch(
        "DROP TABLE recipes_fts;
         DROP TABLE p;
         DROP INDEX IF EXISTS idx_ri_ingredient;
         DROP INDEX IF EXISTS recipes_title_norm;
         CREATE INDEX facts_minutes ON facts(minutes, recipe) WHERE minutes IS NOT NULL;
         CREATE INDEX ingredients_parent ON ingredients(parent_id);
         INSERT INTO search_fts(search_fts) VALUES ('optimize');",
    )?;
    tx.commit()?;
    conn.execute_batch("ANALYZE; VACUUM;")?;
    Ok(())
}

fn compute_facets(conn: &Connection) -> Result<Facets> {
    let group = |sql: &str| -> Result<Vec<Facet>> {
        Ok(conn
            .prepare(sql)?
            .query_map([], |r| {
                Ok(Facet {
                    id: r.get(0)?,
                    count: r.get::<_, i64>(1)? as u64,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    };
    let count = |sql: &str| -> Result<u64> {
        Ok(conn.query_row(sql, [], |r| r.get::<_, i64>(0))? as u64)
    };
    let by = |col: &str| {
        group(&format!(
            "SELECT {col}, COUNT(*) FROM facts WHERE {col} IS NOT NULL GROUP BY 1 ORDER BY 2 DESC, 1"
        ))
    };
    let mut diets = Vec::new();
    for (i, d) in Diet::ALL.iter().enumerate() {
        diets.push(Facet {
            id: d.as_str().to_string(),
            count: count(&format!(
                "SELECT COUNT(*) FROM facts WHERE diets & {} <> 0",
                1 << i
            ))?,
        });
    }
    Ok(Facets {
        recipes: count("SELECT COUNT(*) FROM facts")?,
        ingredients: count("SELECT COUNT(*) FROM ingredient_usage")?,
        courses: by("course")?,
        difficulties: by("difficulty")?,
        diets,
        tags: group(
            "SELECT tag, COUNT(*) FROM tag_postings GROUP BY 1 HAVING COUNT(*) > 1
             ORDER BY 2 DESC, 1 LIMIT 200",
        )?,
        sources: by("source")?,
    })
}

// ---------------------------------------------------------------- reading

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sort {
    /// Best match when there is a text, best quality otherwise.
    #[default]
    Best,
    /// Quickest first; recipes of unknown duration are left out.
    Duration,
}

#[derive(Debug, Clone, Default)]
pub struct BrowseQuery {
    pub text: Option<String>,
    /// Each family must be present (`[[fromage, emmental…], [oeuf]]`).
    pub ingredients: Vec<Vec<String>>,
    pub course: Option<String>,
    pub difficulty: Option<String>,
    pub tag: Option<String>,
    pub source: Option<String>,
    pub max_minutes: Option<u32>,
    pub diets: BTreeSet<Diet>,
    pub sort: Sort,
    /// `next` of the previous page.
    pub cursor: Option<String>,
    pub limit: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecipeCard {
    pub id: String,
    pub title: String,
    pub course: Option<String>,
    pub difficulty: Option<String>,
    pub minutes: Option<u32>,
    pub servings: Option<u32>,
    pub source: String,
    pub diets: Vec<Diet>,
}

/// Number of results, counted up to a limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Count {
    pub value: u64,
    /// False when there are more than `value` results.
    pub exact: bool,
}

/// The `cursor` does not come from a page of the same list.
#[derive(Debug)]
pub struct BadCursor;

impl std::fmt::Display for BadCursor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("curseur invalide")
    }
}

impl std::error::Error for BadCursor {}

#[derive(Debug, Clone)]
pub struct BrowsePage {
    pub items: Vec<RecipeCard>,
    pub next: Option<String>,
    /// Only on the first page.
    pub total: Option<Count>,
}

#[derive(Debug, Clone)]
pub struct DictionaryEntry {
    pub id: String,
    pub name: String,
    pub category: Option<String>,
    pub recipes: u64,
    /// Normalized names, synonyms included.
    pub aliases: Vec<String>,
}

const CARD_COLUMNS: &str =
    "f.recipe, f.id, f.title, f.course, f.difficulty, f.minutes, f.servings, f.source, f.diets";

fn card(r: &rusqlite::Row<'_>) -> rusqlite::Result<(i64, RecipeCard)> {
    let diets: i64 = r.get(8)?;
    Ok((
        r.get(0)?,
        RecipeCard {
            id: r.get(1)?,
            title: r.get(2)?,
            course: r.get(3)?,
            difficulty: r.get(4)?,
            minutes: r.get(5)?,
            servings: r.get(6)?,
            source: r.get(7)?,
            diets: Diet::ALL
                .iter()
                .enumerate()
                .filter(|(i, _)| diets & (1 << i) != 0)
                .map(|(_, d)| *d)
                .collect(),
        },
    ))
}

/// FTS5 query: every word, as a prefix, in any order. `None` without a word
/// of at least two letters.
fn fts_query(text: &str) -> Option<String> {
    let words: Vec<String> = normalize(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 2)
        .filter(|w| !["de", "du", "des", "la", "le", "les", "au", "aux", "et", "en", "un", "une"].contains(w))
        .take(8)
        .map(|w| format!("\"{}\"*", singularize_fr(w)))
        .collect();
    (!words.is_empty()).then(|| words.join(" "))
}

/// Results counted before giving up ("more than 1000").
const COUNT_LIMIT: u64 = 1000;
/// Deepest text result that can be reached page after page.
const MAX_OFFSET: usize = 2000;
/// Postings read per typed ingredient, simplest recipes first: bounds the
/// work of a roll whatever the number of recipes.
const SCAN_LIMIT: usize = 60_000;

impl Catalog {
    /// Open a snapshot for reading only: nothing is created, migrated or
    /// locked, so the file can sit on a read-only volume. Pages are read from
    /// the disk on demand, with at most `cache_kib` kept by this connection.
    pub fn open_snapshot(path: &Path, cache_kib: u32) -> Result<Self> {
        let escaped = path
            .to_string_lossy()
            .replace('%', "%25")
            .replace('?', "%3f")
            .replace('#', "%23");
        let conn = Connection::open_with_flags(
            format!("file:{escaped}?immutable=1"),
            OpenFlags::SQLITE_OPEN_READ_ONLY
                | OpenFlags::SQLITE_OPEN_URI
                | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .with_context(|| format!("ouvrir {}", path.display()))?;
        conn.pragma_update(None, "cache_size", -i64::from(cache_kib))?;
        conn.pragma_update(None, "query_only", "ON")?;
        let version: Option<String> = conn
            .query_row(
                "SELECT value FROM meta WHERE key = 'snapshot_version'",
                [],
                |r| r.get(0),
            )
            .optional()
            .with_context(|| format!("{} n'est pas une base Popote", path.display()))?;
        match version.and_then(|v| v.parse::<i64>().ok()) {
            Some(SNAPSHOT_VERSION) => Ok(Self {
                conn: Mutex::new(conn),
            }),
            Some(v) => bail!(
                "{} : format {v}, format {SNAPSHOT_VERSION} attendu ; refaire `popote export` avec la même version que l'API",
                path.display()
            ),
            None => bail!(
                "{} est la base de travail, pas un export ; la créer avec `popote export --out popote.db`",
                path.display()
            ),
        }
    }

    /// Interrupt any query still running at `deadline`.
    pub fn set_deadline(&self, deadline: Option<Instant>) -> Result<()> {
        self.conn()
            .progress_handler(2000, deadline.map(|d| move || Instant::now() >= d))?;
        Ok(())
    }

    /// A value written by the export (`exported_at`, `version`…).
    pub fn meta(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn()
            .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
            .optional()?)
    }

    pub fn facets(&self) -> Result<Facets> {
        let json = self.meta("facets")?.context("snapshot sans `facets`")?;
        Ok(serde_json::from_str(&json)?)
    }

    /// Every ingredient used by a recipe, most used first.
    pub fn dictionary(&self) -> Result<Vec<DictionaryEntry>> {
        let conn = self.conn();
        let mut aliases: HashMap<String, Vec<String>> = HashMap::new();
        let mut stmt = conn.prepare("SELECT ingredient_id, alias FROM ingredient_aliases")?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            aliases.entry(r.get(0)?).or_default().push(r.get(1)?);
        }
        let mut stmt = conn.prepare(
            "SELECT i.id, i.name, i.category, u.recipes FROM ingredient_usage u
             JOIN ingredients i ON i.id = u.ingredient_id ORDER BY u.recipes DESC, i.id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(DictionaryEntry {
                id: r.get(0)?,
                name: r.get(1)?,
                category: r.get(2)?,
                recipes: r.get::<_, i64>(3)? as u64,
                aliases: vec![],
            })
        })?;
        let mut out = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        for e in &mut out {
            let name = normalize(&e.name);
            e.aliases = aliases.remove(&e.id).unwrap_or_default();
            e.aliases.retain(|a| *a != name);
            e.aliases.insert(0, name);
        }
        Ok(out)
    }

    /// Pantry proposed by default: `(id, name)`.
    pub fn default_pantry(&self) -> Result<Vec<(String, String)>> {
        let conn = self.conn();
        let mut stmt =
            conn.prepare("SELECT id, name FROM ingredients WHERE is_pantry = 1 ORDER BY name")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// A page of recipes matching every filter.
    pub fn browse(&self, q: &BrowseQuery) -> Result<BrowsePage> {
        let limit = q.limit.clamp(1, 100);
        let fts = match q.text.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            Some(t) => match fts_query(t) {
                Some(f) => Some(f),
                None => {
                    return Ok(BrowsePage {
                        items: vec![],
                        next: None,
                        total: Some(Count { value: 0, exact: true }),
                    });
                }
            },
            None => None,
        };
        let by_match = fts.is_some() && q.sort == Sort::Best;

        let mut wheres: Vec<String> = Vec::new();
        let mut args: Vec<Sql> = Vec::new();
        if let Some(f) = fts {
            wheres.push(if by_match {
                "search_fts MATCH ?".into()
            } else {
                "f.recipe IN (SELECT rowid FROM search_fts WHERE search_fts MATCH ?)".into()
            });
            args.push(f.into());
        }
        for family in &q.ingredients {
            let marks = vec!["?"; family.len()].join(",");
            wheres.push(format!(
                "f.recipe IN (SELECT recipe FROM postings WHERE ingredient_id IN ({marks}))"
            ));
            args.extend(family.iter().cloned().map(Sql::from));
        }
        if let Some(t) = &q.tag {
            wheres.push("f.recipe IN (SELECT recipe FROM tag_postings WHERE tag = ?)".into());
            args.push(t.to_lowercase().into());
        }
        for (col, v) in [
            ("course", &q.course),
            ("difficulty", &q.difficulty),
            ("source", &q.source),
        ] {
            if let Some(v) = v {
                wheres.push(format!("f.{col} = ?"));
                args.push(v.clone().into());
            }
        }
        if let Some(m) = q.max_minutes {
            wheres.push("f.minutes <= ?".into());
            args.push(i64::from(m).into());
        }
        if !q.diets.is_empty() {
            let mask = diet_mask(&q.diets);
            wheres.push("f.diets & ? = ?".into());
            args.extend([Sql::from(mask), Sql::from(mask)]);
        }
        if q.sort == Sort::Duration {
            wheres.push("f.minutes IS NOT NULL".into());
        }
        let from = if by_match {
            "search_fts JOIN facts f ON f.recipe = search_fts.rowid"
        } else {
            "facts f"
        };
        let clause = |w: &[String]| match w.is_empty() {
            true => String::new(),
            false => format!(" WHERE {}", w.join(" AND ")),
        };
        let conn = self.conn();

        let total = if q.cursor.is_some() {
            None
        } else {
            let n: i64 = conn
                .prepare_cached(&format!(
                    "SELECT COUNT(*) FROM (SELECT 1 FROM {from}{} LIMIT {})",
                    clause(&wheres),
                    COUNT_LIMIT + 1
                ))?
                .query_row(params_from_iter(&args), |r| r.get(0))?;
            Some(Count {
                value: (n as u64).min(COUNT_LIMIT),
                exact: n as u64 <= COUNT_LIMIT,
            })
        };

        // Position: an offset for text matches, the last row seen otherwise.
        let width = if !by_match && q.sort == Sort::Duration { 2 } else { 1 };
        let cursor: Option<Vec<i64>> = match &q.cursor {
            None => None,
            Some(c) => Some(
                c.split('.')
                    .map(|x| x.parse::<i64>())
                    .collect::<Result<Vec<_>, _>>()
                    .ok()
                    .filter(|c| c.len() == width && c.iter().all(|x| *x >= 0))
                    .ok_or(BadCursor)?,
            ),
        };
        let mut offset = 0usize;
        let order = if by_match {
            offset = cursor.map_or(0, |c| c[0] as usize).min(MAX_OFFSET);
            "bm25(search_fts, 10.0, 3.0, 4.0), f.recipe"
        } else if q.sort == Sort::Duration {
            if let Some(c) = cursor {
                wheres.push("(f.minutes, f.recipe) > (?, ?)".into());
                args.extend(c.into_iter().map(Sql::from));
            }
            "f.minutes, f.recipe"
        } else {
            if let Some(c) = cursor {
                wheres.push("f.recipe > ?".into());
                args.extend(c.into_iter().map(Sql::from));
            }
            "f.recipe"
        };
        let mut rows: Vec<(i64, RecipeCard)> = conn
            .prepare_cached(&format!(
                "SELECT {CARD_COLUMNS} FROM {from}{} ORDER BY {order} LIMIT {} OFFSET {offset}",
                clause(&wheres),
                limit + 1
            ))?
            .query_map(params_from_iter(&args), card)?
            .collect::<rusqlite::Result<_>>()?;
        let more = rows.len() > limit;
        rows.truncate(limit);
        let next = match rows.last() {
            Some(_) if more && by_match => {
                Some(offset + limit).filter(|o| *o < MAX_OFFSET).map(|o| o.to_string())
            }
            Some((recipe, c)) if more && q.sort == Sort::Duration => {
                Some(format!("{}.{recipe}", c.minutes.unwrap_or(0)))
            }
            Some((recipe, _)) if more => Some(recipe.to_string()),
            _ => None,
        };
        Ok(BrowsePage {
            items: rows.into_iter().map(|(_, c)| c).collect(),
            next,
            total,
        })
    }

    /// Card of each recipe id, in the same order (unknown ids are skipped).
    pub fn cards(&self, ids: &[&str]) -> Result<Vec<RecipeCard>> {
        let conn = self.conn();
        let mut stmt =
            conn.prepare_cached(&format!("SELECT {CARD_COLUMNS} FROM facts f WHERE f.id = ?1"))?;
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            out.extend(stmt.query_row([id], card).optional()?.map(|(_, c)| c));
        }
        Ok(out)
    }

    /// The `limit` most promising recipes for the dice, and how many recipes
    /// use at least one of the ingredients. `groups` holds one family of ids
    /// per typed word. The exact ranking is done afterwards by
    /// `popote_core::roll` on this short list.
    pub fn shortlist(
        &self,
        groups: &[BTreeSet<String>],
        diets: &BTreeSet<Diet>,
        limit: usize,
    ) -> Result<(Vec<Candidate>, usize)> {
        #[derive(Clone, Copy)]
        struct Seen {
            groups: u32,
            matched: u16,
            required: u16,
            compatible: bool,
        }
        let mask = diet_mask(diets);
        let conn = self.conn();
        let mut seen: HashMap<i64, Seen> = HashMap::new();
        {
            let mut stmt = conn.prepare_cached(
                "SELECT recipe, required, diets FROM postings WHERE ingredient_id = ?1
                 ORDER BY required, recipe LIMIT ?2",
            )?;
            for (g, family) in groups.iter().take(32).enumerate() {
                let mut budget = SCAN_LIMIT;
                for id in family {
                    let mut rows = stmt.query(params![id, budget as i64])?;
                    while let Some(r) = rows.next()? {
                        budget -= 1;
                        let required: i64 = r.get(1)?;
                        let ok: i64 = r.get(2)?;
                        let s = seen.entry(r.get(0)?).or_insert(Seen {
                            groups: 0,
                            matched: 0,
                            required: required as u16,
                            compatible: ok & mask == mask,
                        });
                        s.groups |= 1 << g;
                        s.matched += 1;
                    }
                    if budget == 0 {
                        break;
                    }
                }
            }
        }
        let found = seen.len();
        let mut order: Vec<(i64, Seen)> = seen.into_iter().collect();
        // Same criteria as the final score, without substitutions.
        let estimate = |s: &Seen| {
            let required = f64::from(s.required.max(s.matched));
            0.40 * f64::from(s.matched) / required - 0.06 * (required - f64::from(s.matched))
        };
        let by_promise = |a: &(i64, Seen), b: &(i64, Seen)| {
            b.1.compatible
                .cmp(&a.1.compatible)
                .then(b.1.groups.count_ones().cmp(&a.1.groups.count_ones()))
                .then(estimate(&b.1).total_cmp(&estimate(&a.1)))
                .then(a.0.cmp(&b.0))
        };
        // Some recipes breaking a diet stay in the list: the dice can adapt
        // them (an egg replaced by apple sauce).
        let mut picked: Vec<i64> = Vec::with_capacity(limit);
        let adaptable = if mask == 0 { 0 } else { limit / 2 };
        order.sort_unstable_by(by_promise);
        let split = order.partition_point(|(_, s)| s.compatible);
        let (good, rest) = order.split_at(split);
        let take_rest = rest.len().min(adaptable.max(limit.saturating_sub(good.len())));
        picked.extend(good.iter().take(limit - take_rest).map(|(r, _)| *r));
        picked.extend(rest.iter().take(take_rest).map(|(r, _)| *r));
        picked.sort_unstable();

        let mut stmt = conn.prepare_cached(
            "SELECT f.id, f.title, d.quality, f.course, d.techniques, d.ingredients
             FROM dice_cards d JOIN facts f ON f.recipe = d.recipe WHERE d.recipe = ?1",
        )?;
        let mut out = Vec::with_capacity(picked.len());
        for recipe in picked {
            let (c, json) = stmt.query_row([recipe], |r| {
                Ok((
                    Candidate {
                        recipe_id: r.get(0)?,
                        title: r.get(1)?,
                        quality: r.get(2)?,
                        course: r.get(3)?,
                        techniques: json_list(r.get(4)?)
                            .iter()
                            .filter_map(|t| Technique::parse(t))
                            .collect(),
                        ingredients: vec![],
                    },
                    r.get::<_, String>(5)?,
                ))
            })?;
            let list: Vec<CardIngredient> = serde_json::from_str(&json)?;
            out.push(Candidate {
                ingredients: list
                    .into_iter()
                    .map(|(ingredient_id, optional, quantity, unit, role)| CandidateIngredient {
                        ingredient_id,
                        optional,
                        quantity,
                        unit,
                        role: role.and_then(|r| Role::parse(&r)),
                    })
                    .collect(),
                ..c
            });
        }
        Ok((out, found))
    }
}
