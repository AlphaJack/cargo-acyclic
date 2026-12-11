# Changelog

## [0.2.0](https://github.com/AlphaJack/cargo-acyclic/compare/v0.1.0...v0.2.0) - 2026-12-11

### Added

- **breaking**: Add --help and make mermaid a command ([#10](https://github.com/AlphaJack/cargo-acyclic/pull/10))

#### Check

- **breaking**: Check every target of a crate ([#9](https://github.com/AlphaJack/cargo-acyclic/pull/9))
- **breaking**: Name the setting of an allowed cycle reason, as in #[expect] ([#12](https://github.com/AlphaJack/cargo-acyclic/pull/12))
- **breaking**: Check unpublished crates too ([#3](https://github.com/AlphaJack/cargo-acyclic/pull/3))
- Skip recursive types and type states, and allow calls up ([#11](https://github.com/AlphaJack/cargo-acyclic/pull/11))
- Report each kind of problem under one heading ([#7](https://github.com/AlphaJack/cargo-acyclic/pull/7))

#### Mermaid

- Draw several modules and those below them ([#6](https://github.com/AlphaJack/cargo-acyclic/pull/6))

### Fixed

- Update serde_json to 1.0.157 ([#5](https://github.com/AlphaJack/cargo-acyclic/pull/5))

#### Check

- Only a field's type owns what it names, not a bound ([#13](https://github.com/AlphaJack/cargo-acyclic/pull/13))
- Read the fields of items declared in a macro's call ([#14](https://github.com/AlphaJack/cargo-acyclic/pull/14))

## [0.1.0](https://github.com/AlphaJack/cargo-acyclic/releases/tag/v0.1.0) - 2026-11-13

### Added

- Cargo acyclic

### Fixed

- Match SCIP paths on Windows ([#1](https://github.com/AlphaJack/cargo-acyclic/pull/1))
