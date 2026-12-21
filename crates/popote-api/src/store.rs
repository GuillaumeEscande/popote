//! The snapshot being served: a few read-only connections, what is kept in
//! memory, and the replacement of the file while the API runs.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime};

use anyhow::Result;
use popote_catalog::{Catalog, DictionaryEntry, Facets};
use popote_query::Reference;

pub struct Snapshot {
    path: PathBuf,
    cache_kib: u32,
    idle: Mutex<Vec<Catalog>>,
    pub reference: Reference,
    pub dictionary: Vec<DictionaryEntry>,
    pub pantry: Vec<(String, String)>,
    pub facets: Facets,
    pub version: String,
    pub exported_at: String,
    /// Changes with the data and with the program.
    pub etag: String,
}

impl Snapshot {
    fn open(path: &Path, cache_kib: u32, signature: &Signature) -> Result<Self> {
        let c = Catalog::open_snapshot(path, cache_kib)?;
        let version = c.meta("version")?.unwrap_or_default();
        let exported_at = c.meta("exported_at")?.unwrap_or_default();
        let stamp = signature
            .modified
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        Ok(Self {
            path: path.to_path_buf(),
            cache_kib,
            reference: Reference::load(&c)?,
            dictionary: c.dictionary()?,
            pantry: c.default_pantry()?,
            facets: c.facets()?,
            etag: format!(
                "W/\"{}-{version}-{stamp:x}-{:x}\"",
                env!("CARGO_PKG_VERSION"),
                signature.size
            ),
            version,
            exported_at,
            idle: Mutex::new(vec![c]),
        })
    }

    /// Run `f` on a connection, interrupted at `deadline`.
    pub fn with<T>(&self, deadline: Instant, f: impl FnOnce(&Catalog) -> Result<T>) -> Result<T> {
        let idle = self.idle.lock().expect("pool poisoned").pop();
        let c = match idle {
            Some(c) => c,
            None => Catalog::open_snapshot(&self.path, self.cache_kib)?,
        };
        c.set_deadline(Some(deadline))?;
        let out = f(&c);
        // At most one connection per worker ever exists, so the pool needs
        // no limit of its own.
        self.idle.lock().expect("pool poisoned").push(c);
        out
    }
}

/// What tells two versions of the file apart.
#[derive(Debug, Clone, PartialEq)]
struct Signature {
    size: u64,
    modified: SystemTime,
    #[cfg(unix)]
    inode: u64,
}

impl Signature {
    fn of(path: &Path) -> Option<Self> {
        let m = std::fs::metadata(path).ok()?;
        Some(Self {
            size: m.len(),
            modified: m.modified().ok()?,
            #[cfg(unix)]
            inode: std::os::unix::fs::MetadataExt::ino(&m),
        })
    }
}

pub struct Store {
    path: PathBuf,
    cache_kib: u32,
    current: RwLock<Option<Arc<Snapshot>>>,
    watch: Mutex<Watch>,
}

#[derive(Default)]
struct Watch {
    /// File behind the current snapshot (or the last one refused).
    handled: Option<Signature>,
    /// File seen by the previous check.
    last: Option<Signature>,
}

impl Store {
    /// The file may be missing at start: the API waits for it.
    pub fn open(path: PathBuf, cache_kib: u32) -> Self {
        let s = Self {
            path,
            cache_kib,
            current: RwLock::new(None),
            watch: Mutex::default(),
        };
        s.watch.lock().expect("watch poisoned").last = Signature::of(&s.path);
        s.refresh();
        if s.current().is_none() {
            tracing::warn!("en attente d'une base valide : {}", s.path.display());
        }
        s
    }

    pub fn current(&self) -> Option<Arc<Snapshot>> {
        self.current.read().expect("store poisoned").clone()
    }

    /// Load the file if it changed and is no longer being written (same size
    /// and date as at the previous check). The current snapshot stays in use
    /// if the new file is not valid. Returns whether the snapshot changed.
    pub fn refresh(&self) -> bool {
        let seen = Signature::of(&self.path);
        let mut watch = self.watch.lock().expect("watch poisoned");
        let stable = watch.last == seen;
        watch.last.clone_from(&seen);
        let Some(signature) = seen.filter(|s| stable && watch.handled.as_ref() != Some(s)) else {
            return false;
        };
        watch.handled = Some(signature.clone());
        match Snapshot::open(&self.path, self.cache_kib, &signature) {
            Ok(s) => {
                tracing::info!(
                    recipes = s.facets.recipes,
                    version = %s.version,
                    exported_at = %s.exported_at,
                    "base chargée"
                );
                *self.current.write().expect("store poisoned") = Some(Arc::new(s));
                true
            }
            Err(e) => {
                tracing::error!("base refusée, l'ancienne reste en service : {e:#}");
                false
            }
        }
    }

    /// Check the file regularly, for ever.
    pub async fn watch(self: Arc<Self>, every: Duration) {
        loop {
            tokio::time::sleep(every).await;
            let store = self.clone();
            if tokio::task::spawn_blocking(move || store.refresh())
                .await
                .is_err()
            {
                tracing::error!("la surveillance de la base a échoué");
            }
        }
    }
}
