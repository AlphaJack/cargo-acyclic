//! `cargo acyclic` on `tests/shop`, a crate with a cycle, uses of later layers, and settings left from what is gone,
//! a binary with a cycle of its own that calls the library, and an example with a call up; and `seed`, an
//! unpublished crate with a cycle. Of the item cycles only those through a trait's signature or a reference count: a
//! recursive type and states that return each other do not, and an allowed call up does not either.

use std::process::Command;

#[test]
#[expect(clippy::disallowed_methods, reason = "the test runs the binary")]
fn a_shop_with_every_problem() {
    let out = Command::new(env!("CARGO_BIN_EXE_cargo-acyclic"))
        .arg("acyclic")
        .current_dir(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("shop"))
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8(out.stderr).unwrap(),
        "modules that depend on each other:
  seed::customers -> seed::orders (seed/src/customers.rs:2, 1 use)
  seed::orders -> seed::customers (seed/src/orders.rs:2, 1 use)

  shop::cart -> shop::catalog (src/cart/line.rs:2, 1 use)
  shop::catalog -> shop::checkout (src/catalog.rs:2, 1 use)
  shop::checkout -> shop::money (src/checkout.rs:2, 1 use)
  shop::money -> shop::cart (src/money.rs:2, 1 use)

  shop_bin_shop::receipt -> shop_bin_shop::till (src/receipt.rs:2, 1 use)
  shop_bin_shop::till -> shop_bin_shop::receipt (src/till.rs:3, 1 use)

items that depend on each other:
  shop::cart::Cart -> shop::cart::Line (src/cart.rs:5, 1 use)
  shop::cart::Line -> shop::cart::Cart (src/cart.rs:9, 1 use)

  shop::checkout::Coupon -> shop::checkout::Discount (src/checkout.rs:18, 1 use)
  shop::checkout::Discount -> shop::checkout::Coupon (src/checkout.rs:15, 1 use)

  shop::checkout::Pricing -> shop::checkout::Quote (src/checkout.rs:7, 1 use)
  shop::checkout::Quote -> shop::checkout::Pricing (src/checkout.rs:11, 1 use)

functions that call their module's ancestors' free functions:
  shop_example_tour::guide::step -> shop_example_tour::start (examples/tour.rs:3)

modules that use a later layer:
  shop::catalog -> shop::checkout (src/catalog.rs:2, 1 use)
  shop::money -> shop::cart::line (src/money.rs:2, 1 use)

layers that name no module; fix the acyclic settings:
  shop::basket

allowed cycles that are no longer cycles; remove them from the acyclic settings:
  shop::Order, shop::Line (a cycle that is gone)

allowed calls up that no function makes; remove them from the acyclic settings:
  shop::catalog (calls that are gone)
"
    );
    assert_eq!(out.status.code(), Some(1));
}

/// On a terminal, here forced as `CLICOLOR_FORCE` does, a kind of problem is bold red, the modules bold and the place
/// dim.
#[test]
#[expect(clippy::disallowed_methods, reason = "the test runs the binary")]
fn a_terminal_shows_problems_in_color() {
    let out = Command::new(env!("CARGO_BIN_EXE_cargo-acyclic"))
        .arg("acyclic")
        .env("CLICOLOR_FORCE", "1")
        .current_dir(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("shop"))
        .output()
        .unwrap();
    let stderr = String::from_utf8(out.stderr).unwrap();
    let lines: Vec<&str> = stderr.lines().take(2).collect();
    assert_eq!(
        lines,
        [
            "\x1b[1m\x1b[31mmodules that depend on each other:\x1b[0m",
            "  \x1b[1mseed::customers\x1b[0m -> \x1b[1mseed::orders\x1b[0m \x1b[2m(seed/src/customers.rs:2, 1 use)\x1b[0m",
        ]
    );
}
