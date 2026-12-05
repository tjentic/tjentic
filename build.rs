//! Rebuilds when a migration is added or renamed, so `embed_migrations!` embeds the store's
//! current baseline.

fn main() {
    println!("cargo:rerun-if-changed=migrations");
}
