use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use sha2::{Digest, Sha256};

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// Content-addressed storage for raw documents and stage outputs.
pub trait BlobStore: Send + Sync {
    fn put(&self, bytes: &[u8]) -> Result<String>;
    fn get(&self, hash: &str) -> Result<Vec<u8>>;
}

/// Blobs as zstd files sharded by hash prefix: `ab/cd/abcd….zst`.
pub struct FsBlobStore {
    root: PathBuf,
    level: i32,
}

impl FsBlobStore {
    pub fn open(root: impl AsRef<Path>) -> Result<Self> {
        let root = root.as_ref().to_path_buf();
        fs::create_dir_all(&root).with_context(|| format!("create {}", root.display()))?;
        Ok(Self { root, level: 3 })
    }

    fn path(&self, hash: &str) -> PathBuf {
        self.root
            .join(&hash[0..2])
            .join(&hash[2..4])
            .join(format!("{hash}.zst"))
    }
}

impl BlobStore for FsBlobStore {
    fn put(&self, bytes: &[u8]) -> Result<String> {
        let hash = sha256_hex(bytes);
        let path = self.path(&hash);
        if path.exists() {
            return Ok(hash);
        }
        let dir = path.parent().expect("sharded path has a parent");
        fs::create_dir_all(dir)?;
        let compressed = zstd::encode_all(bytes, self.level)?;
        // Write then rename: a blob is either complete or absent.
        let tmp = dir.join(format!(".{hash}.{}.tmp", std::process::id()));
        let mut f = fs::File::create(&tmp)?;
        f.write_all(&compressed)?;
        f.sync_data().ok();
        fs::rename(&tmp, &path)?;
        Ok(hash)
    }

    fn get(&self, hash: &str) -> Result<Vec<u8>> {
        anyhow::ensure!(hash.len() == 64, "invalid blob hash {hash}");
        let path = self.path(hash);
        let compressed = fs::read(&path).with_context(|| format!("read blob {hash}"))?;
        Ok(zstd::decode_all(&compressed[..])?)
    }
}
