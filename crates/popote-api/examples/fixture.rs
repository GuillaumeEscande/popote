//! Write the test catalog for the browser tests:
//! cargo run -p popote-api --example fixture -- <dir>   → <dir>/popote.db

#[path = "../tests/fixture/mod.rs"]
mod fixture;

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("dossier"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = fixture::install(&dir, fixture::DISHES);
    println!("{}", db.display());
}
