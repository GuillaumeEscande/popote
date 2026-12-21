//! Inflate a catalog by duplicating its recipes, to measure the API on large
//! volumes without any LLM work, then export it as a snapshot.
//!
//! cargo run --release -p popote-query --example inflate -- data/popote.db big.db 100000

use std::path::PathBuf;

use anyhow::{Context, Result};
use popote_catalog::Catalog;

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let usage = "usage : inflate <catalogue.db> <sortie.db> <nombre de recettes>";
    let from = PathBuf::from(args.next().context(usage)?);
    let out = PathBuf::from(args.next().context(usage)?);
    let wanted: u64 = args.next().context(usage)?.parse()?;

    let work = out.with_extension("work.db");
    for ext in ["work.db", "work.db-wal", "work.db-shm"] {
        let _ = std::fs::remove_file(out.with_extension(ext));
    }
    Catalog::open(&from)?.copy_to(&work)?;
    let catalog = Catalog::open(&work)?;
    let n = catalog.inflate(wanted)?;
    println!("{n} recettes, export…");
    catalog.export(&out)?;
    drop(catalog);
    for ext in ["work.db", "work.db-wal", "work.db-shm"] {
        let _ = std::fs::remove_file(out.with_extension(ext));
    }
    println!(
        "{} : {} Mo",
        out.display(),
        std::fs::metadata(&out)?.len() / 1_000_000
    );
    Ok(())
}
