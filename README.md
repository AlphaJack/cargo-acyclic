# cargo acyclic

cargo acyclic checks the structure of a Rust workspace. It finds three kinds of problems:

- Cycles between modules. It also finds cycles between items through their fields and signatures, but not a recursive type, whose cycle runs through fields only.
- Calls up the module tree. No function calls a free function of a parent module. If a parent and its children share a helper then the helper goes in a module of its own.
- Layers out of order. If the workspace declares layers then a module uses only the layers before its own.

It checks every target of every crate of the workspace, published or not: libraries, binaries, examples, tests, benches and build scripts. A target is named as the crate's library, or as its binary if it has none. Every other target adds its kind and name: `shop_bin_till`, `shop_example_tour`, `shop_test_checkout`, `shop_build`.

## Install

```sh
rustup component add rust-analyzer
cargo binstall cargo-acyclic
```

## Run

```sh
cargo acyclic

# the module graph as a Mermaid flowchart with problems in bold red
cargo acyclic mermaid > layout.mmd

# only those modules and the modules below them
cargo acyclic mermaid shop::cart shop::checkout
```

The exit code tells the result:

| Code | Result |
|---|---|
| 0 | No problems |
| 1 | One or more problems |
| 2 | No result, for example because the settings do not parse |

## Optional settings

Put the settings in the root `Cargo.toml` of the workspace. A crate without a workspace uses `[package.metadata.acyclic]` instead.

```toml
[workspace.metadata.acyclic]
# Cycles and calls up to allow, each with the reason it is there. A cycle entry names the exact cycle.
# A calls_up_to entry allows calls from below a module to its free functions.
allow = [
    { cycle = ["shop::Order", "shop::Line"], reason = "an order holds lines that name their order" },
    { calls_up_to = "shop::orders", reason = "refunds number like orders" },
]
# Modules in order. Each module may use the modules before it and never one after it.
# An entry is a module or a list of modules on the same layer.
layers = ["shop::money", "shop::catalog", ["shop::cart", "shop::checkout"]]
```

The check fails if a setting names a module, a cycle or a call up that is no longer there.

## Internals

- rust-analyzer indexes the workspace as [SCIP](https://github.com/sourcegraph/scip) into `target/acyclic`. The index has every feature and no tests. A later run reuses it while no file of the workspace changes its size or modification time; `target` and `.git` do not count. On a terminal a line shows the seconds the index has taken and those left, judged by the last index.
- syn tells function bodies from signatures. A module uses what its items name in their bodies too. An item uses only what its fields and signatures name, but not the signatures of its own inherent methods: `DraftOrder::place` returning a `PlacedOrder` is code, as in a body.
