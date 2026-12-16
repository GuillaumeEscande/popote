use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use anyhow::{Context, Result, anyhow};
use rusqlite::{Connection, OptionalExtension, params};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::blob::{BlobStore, FsBlobStore};
use crate::*;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS sources (
  id          INTEGER PRIMARY KEY,
  name        TEXT UNIQUE NOT NULL,
  adapter     TEXT NOT NULL,
  config_json TEXT NOT NULL,
  lang        TEXT NOT NULL,
  license     TEXT NOT NULL,
  cursor      TEXT,
  exhausted   INTEGER NOT NULL DEFAULT 0,
  updated_at  TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS items (
  id            INTEGER PRIMARY KEY,
  source_id     INTEGER NOT NULL REFERENCES sources(id),
  external_id   TEXT NOT NULL,
  url           TEXT,
  discovered_at TEXT NOT NULL,
  UNIQUE (source_id, external_id)
);

-- One row per (item, stage, stage_version): history is kept when a stage
-- version changes (new prompt, new model), which makes A/B comparisons and
-- rollbacks possible.
CREATE TABLE IF NOT EXISTS artifacts (
  item_id       INTEGER NOT NULL REFERENCES items(id),
  stage         TEXT NOT NULL,
  stage_version TEXT NOT NULL,
  input_hash    TEXT,
  output_hash   TEXT,
  status        TEXT NOT NULL,
  error         TEXT,
  attempts      INTEGER NOT NULL DEFAULT 1,
  duration_ms   INTEGER NOT NULL DEFAULT 0,
  created_at    TEXT NOT NULL,
  PRIMARY KEY (item_id, stage, stage_version)
);
CREATE INDEX IF NOT EXISTS artifacts_stage_status ON artifacts(stage, status);

-- Work queue: one row per pending (stage, item).
CREATE TABLE IF NOT EXISTS jobs (
  stage        TEXT NOT NULL,
  item_id      INTEGER NOT NULL,
  available_at INTEGER NOT NULL,
  lease_until  INTEGER,
  attempts     INTEGER NOT NULL DEFAULT 0,
  last_error   TEXT,
  PRIMARY KEY (stage, item_id)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS jobs_ready ON jobs(stage, available_at);
"#;

pub struct SqliteStore {
    conn: Mutex<Connection>,
    blobs: FsBlobStore,
}

fn now_rfc3339() -> String {
    OffsetDateTime::now_utc()
        .format(&Rfc3339)
        .unwrap_or_default()
}

/// Additive migrations for databases created by earlier versions.
fn migrate(conn: &Connection) -> Result<()> {
    let has_force: bool = conn
        .prepare("SELECT 1 FROM pragma_table_info('jobs') WHERE name = 'force'")?
        .exists([])?;
    if !has_force {
        conn.execute_batch("ALTER TABLE jobs ADD COLUMN force INTEGER NOT NULL DEFAULT 0")?;
    }
    Ok(())
}

fn serde_redo(redo: &[&str]) -> String {
    let quoted: Vec<String> = redo.iter().map(|s| format!("\"{s}\"")).collect();
    format!("[{}]", quoted.join(","))
}

fn now_unix() -> i64 {
    OffsetDateTime::now_utc().unix_timestamp()
}

impl SqliteStore {
    pub fn open(db_path: impl AsRef<Path>, blob_dir: impl AsRef<Path>) -> Result<Self> {
        let db_path = db_path.as_ref();
        if let Some(dir) = db_path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let conn = Connection::open(db_path)
            .with_context(|| format!("open pipeline db {}", db_path.display()))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.busy_timeout(std::time::Duration::from_secs(30))?;
        conn.execute_batch(SCHEMA)?;
        migrate(&conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
            blobs: FsBlobStore::open(blob_dir)?,
        })
    }

    fn conn(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().expect("pipeline db mutex poisoned")
    }
}

fn artifact_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<ArtifactRow> {
    Ok(ArtifactRow {
        stage: r.get(0)?,
        stage_version: r.get(1)?,
        input_hash: r.get(2)?,
        output_hash: r.get(3)?,
        status: r.get(4)?,
        error: r.get(5)?,
        attempts: r.get(6)?,
        duration_ms: r.get::<_, i64>(7)? as u64,
        created_at: r.get(8)?,
    })
}

const ARTIFACT_COLS: &str = "stage, stage_version, input_hash, output_hash, status, error, attempts, duration_ms, created_at";

impl SqliteStore {
    fn enqueue_with(&self, stage: &str, item_ids: &[i64], force: bool) -> Result<usize> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let mut n = 0;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO jobs (stage, item_id, available_at, force) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(stage, item_id) DO UPDATE SET available_at = excluded.available_at,
                   lease_until = NULL, attempts = 0, last_error = NULL,
                   force = MAX(force, excluded.force)",
            )?;
            let now = now_unix();
            for id in item_ids {
                n += stmt.execute(params![stage, id, now, force as i64])?;
            }
        }
        tx.commit()?;
        Ok(n)
    }
}

impl PipelineStore for SqliteStore {
    fn upsert_source(
        &self,
        name: &str,
        adapter: &str,
        config_json: &str,
        lang: &str,
        license: &str,
    ) -> Result<i64> {
        let conn = self.conn();
        conn.execute(
            "INSERT INTO sources (name, adapter, config_json, lang, license, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(name) DO UPDATE SET adapter = excluded.adapter,
               config_json = excluded.config_json, lang = excluded.lang,
               license = excluded.license, updated_at = excluded.updated_at",
            params![name, adapter, config_json, lang, license, now_rfc3339()],
        )?;
        Ok(
            conn.query_row("SELECT id FROM sources WHERE name = ?1", [name], |r| {
                r.get(0)
            })?,
        )
    }

    fn sources(&self) -> Result<Vec<SourceRow>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id, name, adapter, lang, license, cursor, exhausted FROM sources ORDER BY id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(SourceRow {
                id: r.get(0)?,
                name: r.get(1)?,
                adapter: r.get(2)?,
                lang: r.get(3)?,
                license: r.get(4)?,
                cursor: r.get(5)?,
                exhausted: r.get::<_, i64>(6)? != 0,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn set_source_cursor(
        &self,
        source_id: i64,
        cursor: Option<&str>,
        exhausted: bool,
    ) -> Result<()> {
        self.conn().execute(
            "UPDATE sources SET cursor = ?2, exhausted = ?3, updated_at = ?4 WHERE id = ?1",
            params![source_id, cursor, exhausted as i64, now_rfc3339()],
        )?;
        Ok(())
    }

    fn upsert_items(&self, source_id: i64, items: &[NewItem]) -> Result<Vec<(i64, bool)>> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let now = now_rfc3339();
        let mut out = Vec::with_capacity(items.len());
        {
            let mut insert = tx.prepare(
                "INSERT OR IGNORE INTO items (source_id, external_id, url, discovered_at)
                 VALUES (?1, ?2, ?3, ?4)",
            )?;
            let mut select =
                tx.prepare("SELECT id FROM items WHERE source_id = ?1 AND external_id = ?2")?;
            for item in items {
                let inserted =
                    insert.execute(params![source_id, item.external_id, item.url, now])? == 1;
                let id: i64 =
                    select.query_row(params![source_id, item.external_id], |r| r.get(0))?;
                out.push((id, inserted));
            }
        }
        tx.commit()?;
        Ok(out)
    }

    fn item(&self, item_id: i64) -> Result<ItemRow> {
        self.conn()
            .query_row(
                "SELECT i.id, i.source_id, s.name, i.external_id, i.url
                 FROM items i JOIN sources s ON s.id = i.source_id WHERE i.id = ?1",
                [item_id],
                |r| {
                    Ok(ItemRow {
                        id: r.get(0)?,
                        source_id: r.get(1)?,
                        source_name: r.get(2)?,
                        external_id: r.get(3)?,
                        url: r.get(4)?,
                    })
                },
            )
            .with_context(|| format!("item {item_id} not found"))
    }

    fn find_item(&self, source: &str, external_id: &str) -> Result<Option<ItemRow>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT i.id, i.source_id, s.name, i.external_id, i.url
                 FROM items i JOIN sources s ON s.id = i.source_id
                 WHERE s.name = ?1 AND i.external_id = ?2",
                params![source, external_id],
                |r| {
                    Ok(ItemRow {
                        id: r.get(0)?,
                        source_id: r.get(1)?,
                        source_name: r.get(2)?,
                        external_id: r.get(3)?,
                        url: r.get(4)?,
                    })
                },
            )
            .optional()?)
    }

    fn put_blob(&self, bytes: &[u8]) -> Result<String> {
        self.blobs.put(bytes)
    }

    fn get_blob(&self, hash: &str) -> Result<Vec<u8>> {
        self.blobs.get(hash)
    }

    fn record(&self, a: &ArtifactRecord) -> Result<()> {
        self.conn().execute(
            "INSERT INTO artifacts (item_id, stage, stage_version, input_hash, output_hash,
                                    status, error, attempts, duration_ms, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(item_id, stage, stage_version) DO UPDATE SET
               input_hash = excluded.input_hash, output_hash = excluded.output_hash,
               status = excluded.status, error = excluded.error,
               attempts = excluded.attempts, duration_ms = excluded.duration_ms,
               created_at = excluded.created_at",
            params![
                a.item_id,
                a.stage,
                a.stage_version,
                a.input_hash,
                a.output_hash,
                a.status.as_str(),
                a.error,
                a.attempts,
                a.duration_ms as i64,
                now_rfc3339()
            ],
        )?;
        Ok(())
    }

    fn latest_ok(&self, item_id: i64, stage: &str) -> Result<Option<ArtifactRow>> {
        Ok(self
            .conn()
            .query_row(
                &format!(
                    "SELECT {ARTIFACT_COLS} FROM artifacts
                     WHERE item_id = ?1 AND stage = ?2 AND status = 'ok'
                     ORDER BY created_at DESC LIMIT 1"
                ),
                params![item_id, stage],
                artifact_row,
            )
            .optional()?)
    }

    fn artifact(&self, item_id: i64, stage: &str, version: &str) -> Result<Option<ArtifactRow>> {
        Ok(self
            .conn()
            .query_row(
                &format!(
                    "SELECT {ARTIFACT_COLS} FROM artifacts
                     WHERE item_id = ?1 AND stage = ?2 AND stage_version = ?3"
                ),
                params![item_id, stage, version],
                artifact_row,
            )
            .optional()?)
    }

    fn history(&self, item_id: i64) -> Result<Vec<ArtifactRow>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(&format!(
            "SELECT {ARTIFACT_COLS} FROM artifacts WHERE item_id = ?1 ORDER BY created_at"
        ))?;
        let rows = stmt.query_map([item_id], artifact_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn latest_for_source(&self, source_id: i64, stage: &str) -> Result<Vec<(i64, ArtifactRow)>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(&format!(
            "SELECT item_id, {ARTIFACT_COLS} FROM (
               SELECT a.*, ROW_NUMBER() OVER (PARTITION BY a.item_id ORDER BY a.created_at DESC) AS rn
               FROM artifacts a JOIN items i ON i.id = a.item_id
               WHERE i.source_id = ?1 AND a.stage = ?2)
             WHERE rn = 1"
        ))?;
        let rows = stmt.query_map(params![source_id, stage], |r| {
            Ok((
                r.get(0)?,
                ArtifactRow {
                    stage: r.get(1)?,
                    stage_version: r.get(2)?,
                    input_hash: r.get(3)?,
                    output_hash: r.get(4)?,
                    status: r.get(5)?,
                    error: r.get(6)?,
                    attempts: r.get(7)?,
                    duration_ms: r.get::<_, i64>(8)? as u64,
                    created_at: r.get(9)?,
                },
            ))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn rejected(&self, stage: &str) -> Result<Vec<(i64, String)>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT item_id, COALESCE(error, '') FROM (
               SELECT item_id, status, error,
                      ROW_NUMBER() OVER (PARTITION BY item_id ORDER BY created_at DESC) AS rn
               FROM artifacts WHERE stage = ?1)
             WHERE rn = 1 AND status = 'rejected' ORDER BY item_id",
        )?;
        let rows = stmt.query_map([stage], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn enqueue(&self, stage: &str, item_ids: &[i64]) -> Result<usize> {
        self.enqueue_with(stage, item_ids, false)
    }

    fn enqueue_forced(&self, stage: &str, item_ids: &[i64]) -> Result<usize> {
        self.enqueue_with(stage, item_ids, true)
    }

    fn claim(&self, stage: &str, limit: usize, lease_secs: i64) -> Result<Vec<Job>> {
        let now = now_unix();
        let mut stmt_conn = self.conn();
        let tx = stmt_conn.transaction()?;
        let jobs: Vec<Job> = {
            let mut stmt = tx.prepare(
                "UPDATE jobs SET lease_until = ?3
                 WHERE stage = ?1 AND item_id IN (
                   SELECT item_id FROM jobs
                   WHERE stage = ?1 AND available_at <= ?2
                     AND (lease_until IS NULL OR lease_until < ?2)
                   ORDER BY available_at, item_id LIMIT ?4)
                 RETURNING item_id, attempts, force",
            )?;
            let rows =
                stmt.query_map(params![stage, now, now + lease_secs, limit as i64], |r| {
                    Ok(Job {
                        item_id: r.get(0)?,
                        attempts: r.get(1)?,
                        force: r.get::<_, i64>(2)? != 0,
                    })
                })?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        tx.commit()?;
        Ok(jobs)
    }

    fn complete(&self, stage: &str, item_id: i64) -> Result<()> {
        self.conn().execute(
            "DELETE FROM jobs WHERE stage = ?1 AND item_id = ?2",
            params![stage, item_id],
        )?;
        Ok(())
    }

    fn retry_later(&self, stage: &str, item_id: i64, error: &str, delay_secs: i64) -> Result<()> {
        self.conn().execute(
            "UPDATE jobs SET attempts = attempts + 1, available_at = ?3, lease_until = NULL,
                             last_error = ?4
             WHERE stage = ?1 AND item_id = ?2",
            params![stage, item_id, now_unix() + delay_secs, error],
        )?;
        Ok(())
    }

    fn queue_depth(&self, stage: &str) -> Result<u64> {
        Ok(self
            .conn()
            .query_row("SELECT COUNT(*) FROM jobs WHERE stage = ?1", [stage], |r| {
                r.get::<_, i64>(0)
            })? as u64)
    }

    fn clear_jobs(&self, stage: &str, source_id: Option<i64>) -> Result<usize> {
        Ok(self.conn().execute(
            "DELETE FROM jobs WHERE stage = ?1
               AND (?2 IS NULL OR item_id IN (SELECT id FROM items WHERE source_id = ?2))",
            params![stage, source_id],
        )?)
    }

    fn requeue_outdated(
        &self,
        stage: &str,
        upstream: Option<&str>,
        version: &str,
        redo: &[&str],
        source: Option<&str>,
    ) -> Result<usize> {
        let redo_json = serde_redo(redo);
        let ids: Vec<i64> = {
            let conn = self.conn();
            let mut stmt = conn.prepare(
                "SELECT i.id FROM items i JOIN sources s ON s.id = i.source_id
                 WHERE (?4 IS NULL OR s.name = ?4)
                   AND (?1 IS NULL OR EXISTS (
                     SELECT 1 FROM artifacts u WHERE u.item_id = i.id AND u.stage = ?1 AND u.status = 'ok'))
                   AND NOT EXISTS (
                     SELECT 1 FROM artifacts d
                     WHERE d.item_id = i.id AND d.stage = ?2
                       AND ((d.stage_version = ?3 AND d.status NOT IN (SELECT value FROM json_each(?5)))
                            -- a stage without upstream (fetch) is done once ok, whatever the version
                            OR (?1 IS NULL AND d.status = 'ok')))",
            )?;
            let rows = stmt
                .query_map(params![upstream, stage, version, source, redo_json], |r| {
                    r.get(0)
                })?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        // Redoing failed/rejected items must bypass the idempotence check.
        self.enqueue_with(stage, &ids, !redo.is_empty())
    }

    fn requeue_status(
        &self,
        stage: &str,
        upstream: Option<&str>,
        statuses: &[&str],
        source: Option<&str>,
    ) -> Result<usize> {
        let ids: Vec<i64> = {
            let conn = self.conn();
            let mut stmt = conn.prepare(
                "WITH latest AS (
                   SELECT a.item_id, a.status,
                          ROW_NUMBER() OVER (PARTITION BY a.item_id ORDER BY a.created_at DESC) AS rn
                   FROM artifacts a WHERE a.stage = ?2)
                 SELECT i.id FROM items i
                 JOIN sources s ON s.id = i.source_id
                 JOIN latest l ON l.item_id = i.id AND l.rn = 1
                 WHERE (?3 IS NULL OR s.name = ?3)
                   AND l.status IN (SELECT value FROM json_each(?4))
                   AND (?1 IS NULL OR EXISTS (
                     SELECT 1 FROM artifacts u WHERE u.item_id = i.id AND u.stage = ?1 AND u.status = 'ok'))",
            )?;
            let rows = stmt.query_map(
                params![upstream, stage, source, serde_redo(statuses)],
                |r| r.get(0),
            )?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        self.enqueue_with(stage, &ids, true)
    }

    fn stage_counts(&self) -> Result<Vec<StageCount>> {
        let conn = self.conn();
        // Latest artifact per (item, stage) decides the item's status.
        let mut stmt = conn.prepare(
            "WITH latest AS (
               SELECT a.item_id, a.stage, a.status,
                      ROW_NUMBER() OVER (PARTITION BY a.item_id, a.stage
                                         ORDER BY a.created_at DESC) AS rn
               FROM artifacts a)
             SELECT s.name, l.stage, l.status, COUNT(*)
             FROM latest l JOIN items i ON i.id = l.item_id JOIN sources s ON s.id = i.source_id
             WHERE l.rn = 1
             GROUP BY s.name, l.stage, l.status",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(StageCount {
                source: r.get(0)?,
                stage: r.get(1)?,
                status: r.get(2)?,
                count: r.get::<_, i64>(3)? as u64,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn queued_counts(&self) -> Result<Vec<(String, u64)>> {
        let conn = self.conn();
        let mut stmt = conn.prepare("SELECT stage, COUNT(*) FROM jobs GROUP BY stage")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as u64)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn recent_errors(&self, limit: usize) -> Result<Vec<(i64, String, String, String)>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT item_id, stage, status, COALESCE(error, '') FROM artifacts
             WHERE status <> 'ok' ORDER BY created_at DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit as i64], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })?;
        rows.collect::<rusqlite::Result<_>>()
            .map_err(|e| anyhow!(e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (SqliteStore, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("popote-store-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let s = SqliteStore::open(dir.join("p.db"), dir.join("blobs")).unwrap();
        (s, dir)
    }

    #[test]
    fn queue_roundtrip() {
        let (s, dir) = store();
        let src = s.upsert_source("t", "metro", "{}", "fr", "x").unwrap();
        let ids = s
            .upsert_items(
                src,
                &[NewItem {
                    external_id: "a".into(),
                    url: None,
                }],
            )
            .unwrap();
        assert!(ids[0].1);
        let again = s
            .upsert_items(
                src,
                &[NewItem {
                    external_id: "a".into(),
                    url: None,
                }],
            )
            .unwrap();
        assert_eq!(ids[0].0, again[0].0);
        assert!(!again[0].1);

        s.enqueue("extract", &[ids[0].0]).unwrap();
        let jobs = s.claim("extract", 10, 60).unwrap();
        assert_eq!(jobs.len(), 1);
        assert!(s.claim("extract", 10, 60).unwrap().is_empty(), "leased");
        s.complete("extract", ids[0].0).unwrap();
        assert_eq!(s.queue_depth("extract").unwrap(), 0);

        let h = s.put_blob(b"hello").unwrap();
        assert_eq!(s.get_blob(&h).unwrap(), b"hello");
        let _ = std::fs::remove_dir_all(dir);
    }
}
