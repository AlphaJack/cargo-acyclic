//! A check that finds nothing names up to five targets, and counts them past that.

use std::{fs, path::Path, process::Command};

#[test]
#[expect(clippy::disallowed_methods, reason = "the test writes a crate and runs the binary")]
fn many_targets_are_counted() {
    let shop = Path::new(env!("CARGO_TARGET_TMPDIR")).join("success");
    fs::remove_dir_all(&shop).ok();
    fs::create_dir_all(shop.join("examples")).unwrap();
    fs::create_dir_all(shop.join("src")).unwrap();
    fs::write(shop.join("Cargo.toml"), "[package]\nname = \"shop\"\nedition = \"2024\"\n\n[workspace]\n").unwrap();
    fs::write(shop.join("src/lib.rs"), "pub struct Product;\n").unwrap();
    for example in ["cart", "catalog", "checkout", "orders", "refunds"] {
        fs::write(shop.join(format!("examples/{example}.rs")), "fn main() {}\n").unwrap();
    }
    let out = Command::new(env!("CARGO_BIN_EXE_cargo-acyclic")).arg("acyclic").current_dir(&shop).output().unwrap();
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "in 6 targets of 1 package: no cycles between modules or items, no calls up, layers in order\n"
    );
    assert_eq!(out.status.code(), Some(0));
}
