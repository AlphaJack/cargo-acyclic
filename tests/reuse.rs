//! `cargo acyclic` reuses its index while no file of the workspace changes, and indexes again once one does.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::SystemTime,
};

#[expect(clippy::disallowed_methods, reason = "the test runs the binary")]
fn acyclic(dir: &Path) -> Option<i32> {
    Command::new(env!("CARGO_BIN_EXE_cargo-acyclic")).arg("acyclic").current_dir(dir).output().unwrap().status.code()
}

/// When each file of the indexes in `target` last changed.
fn indexed(target: &Path) -> Vec<(PathBuf, SystemTime)> {
    let (mut files, mut folders) = (Vec::new(), vec![target.join("acyclic")]);
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let modified = fs::metadata(&path).unwrap().modified().unwrap();
                files.push((path, modified));
            }
        }
    }
    files.sort();
    files
}

/// A crate of one module at `dir`.
#[expect(clippy::disallowed_methods, reason = "the test writes a crate")]
fn shop(dir: &Path) {
    fs::remove_dir_all(dir).ok();
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("Cargo.toml"), "[package]\nname = \"shop\"\nedition = \"2024\"\n\n[workspace]\n").unwrap();
    fs::write(dir.join("Cargo.lock"), "version = 4\n\n[[package]]\nname = \"shop\"\nversion = \"0.0.0\"\n").unwrap();
    fs::write(dir.join("src/lib.rs"), "pub struct Product;\n").unwrap();
}

/// Two workspaces that share a target folder keep an index each: neither indexes again after the other ran.
#[test]
#[expect(clippy::disallowed_methods, reason = "the test runs the binary")]
fn workspaces_that_share_a_target_keep_their_own_index() {
    let tmp = Path::new(env!("CARGO_TARGET_TMPDIR")).join("shared");
    let (target, cart, catalog) = (tmp.join("target"), tmp.join("cart"), tmp.join("catalog"));
    fs::remove_dir_all(&target).ok();
    shop(&cart);
    shop(&catalog);
    let run = |dir: &Path| {
        let out = Command::new(env!("CARGO_BIN_EXE_cargo-acyclic"))
            .arg("acyclic")
            .env("CARGO_TARGET_DIR", &target)
            .current_dir(dir)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0));
    };
    run(&cart);
    run(&catalog);
    let both = indexed(&target);
    run(&cart);
    run(&catalog);
    assert_eq!(indexed(&target), both);
}

#[test]
#[expect(clippy::disallowed_methods, reason = "the test writes a crate")]
fn a_changed_file_indexes_again() {
    let shop = Path::new(env!("CARGO_TARGET_TMPDIR")).join("reuse");
    fs::remove_dir_all(&shop).ok();
    fs::create_dir_all(shop.join("src")).unwrap();
    fs::write(shop.join("Cargo.toml"), "[package]\nname = \"shop\"\nedition = \"2024\"\n\n[workspace]\n").unwrap();
    // As in a workspace that has been built: rust-analyzer would write it on the first run.
    fs::write(shop.join("Cargo.lock"), "version = 4\n\n[[package]]\nname = \"shop\"\nversion = \"0.0.0\"\n").unwrap();
    fs::write(shop.join("src/lib.rs"), "mod cart;\nmod catalog;\n").unwrap();
    fs::write(shop.join("src/catalog.rs"), "pub struct Product;\n").unwrap();
    fs::write(shop.join("src/cart.rs"), "pub struct Line(pub crate::catalog::Product);\n").unwrap();
    assert_eq!(acyclic(&shop), Some(0));
    let first = indexed(&shop.join("target"));
    assert_eq!(acyclic(&shop), Some(0));
    assert_eq!(indexed(&shop.join("target")), first);
    fs::write(shop.join("src/catalog.rs"), "pub struct Product;\npub fn price(_: &crate::cart::Line) {}\n").unwrap();
    assert_eq!(acyclic(&shop), Some(1));
}
