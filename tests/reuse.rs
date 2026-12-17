//! `cargo acyclic` reuses its index while no file of the workspace changes, and indexes again once one does.

use std::{fs, path::Path, process::Command, time::SystemTime};

#[expect(clippy::disallowed_methods, reason = "the test runs the binary")]
fn acyclic(dir: &Path) -> Option<i32> {
    Command::new(env!("CARGO_BIN_EXE_cargo-acyclic")).arg("acyclic").current_dir(dir).output().unwrap().status.code()
}

fn indexed(dir: &Path) -> SystemTime {
    fs::metadata(dir.join("target/acyclic/index.scip")).unwrap().modified().unwrap()
}

#[test]
#[expect(clippy::disallowed_methods, reason = "the test writes a crate")]
fn a_changed_file_indexes_again() {
    let shop = Path::new(env!("CARGO_TARGET_TMPDIR")).join("reuse");
    let _ = fs::remove_dir_all(&shop);
    fs::create_dir_all(shop.join("src")).unwrap();
    fs::write(shop.join("Cargo.toml"), "[package]\nname = \"shop\"\nedition = \"2024\"\n\n[workspace]\n").unwrap();
    // As in a workspace that has been built: rust-analyzer would write it on the first run.
    fs::write(shop.join("Cargo.lock"), "version = 4\n\n[[package]]\nname = \"shop\"\nversion = \"0.0.0\"\n").unwrap();
    fs::write(shop.join("src/lib.rs"), "mod cart;\nmod catalog;\n").unwrap();
    fs::write(shop.join("src/catalog.rs"), "pub struct Product;\n").unwrap();
    fs::write(shop.join("src/cart.rs"), "pub struct Line(pub crate::catalog::Product);\n").unwrap();
    assert_eq!(acyclic(&shop), Some(0));
    let first = indexed(&shop);
    assert_eq!(acyclic(&shop), Some(0));
    assert_eq!(indexed(&shop), first);
    fs::write(shop.join("src/catalog.rs"), "pub struct Product;\npub fn price(_: &crate::cart::Line) {}\n").unwrap();
    assert_eq!(acyclic(&shop), Some(1));
}
