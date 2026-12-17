//! The check: the workspace from `cargo metadata`, its index from rust-analyzer, and what it finds.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    path::{Path, PathBuf},
};

use anstyle::{AnsiColor, Style};
use anyhow::{Context, Result, bail};
use cargo_metadata::{Metadata, Target, TargetKind};

use crate::{
    config::{Allowed, Config, config},
    edge,
    graph::{Graph, Graphs, cycles, graphs, shortest_cycle},
    layers::{unknown, violations},
    mermaid::{Problems, flowchart},
    scip::{Document, Occurrence, Place, documents},
    source::mark,
    symbol::Symbol,
    tree,
};

/// rust-analyzer's settings: those of `rust-analyzer.*` in an editor.
const SETTINGS: &str = r#"{"cargo": {"features": "all"}, "cfg": {"setTest": false}}"#;

/// What `cargo acyclic` prints.
pub(crate) enum Mode<'a> {
    /// What it finds.
    Check,
    /// Only the module graph as a Mermaid flowchart, problems in red. With modules, only them and those below them.
    Mermaid(&'a [&'a str]),
}

/// A target of a package of the workspace, checked as a crate of its own.
struct Crate {
    /// In SCIP's symbols: `cargo-apy`.
    package: String,
    /// In paths: `cargo_apy` for the package's library, `cargo_apy_bin_tool` for its binary `tool`.
    name: String,
    /// The target's root, from the workspace's folder: `runtime/src/lib.rs`.
    root: String,
    /// The root and the files its `mod` declarations load.
    files: BTreeSet<String>,
}

/// What the check finds across the crates.
#[derive(Default)]
struct Found {
    /// Each problem's report, one per kind.
    failures: Vec<String>,
    /// Each module cycle's report, of every crate.
    module_cycles: Vec<String>,
    /// Each item cycle's report, of every crate.
    item_cycles: Vec<String>,
    /// Each call up, of every crate.
    upcalls: Vec<String>,
    modules: Graph,
    uses: Graph,
    problems: Problems,
    /// The allowed cycles and calls up that still happen, by their place in the settings.
    allowed: BTreeSet<usize>,
}

impl Found {
    /// A crate's cycles but recursive types, and its calls up, but the allowed ones.
    fn add(&mut self, graphs: Graphs, allow: &[Allowed]) {
        let Graphs { modules: module_graph, uses, items, links, mut upcalls } = graphs;
        for (modules, graph) in [(true, &module_graph), (false, &items)] {
            for cycle in cycles(graph) {
                if !modules && !edges_within(graph, &cycle).iter().any(|e| links.contains(e)) {
                    continue;
                }
                let exact = |(_, a): &(usize, &Allowed)| {
                    let Allowed::Cycle(a) = a else { return false };
                    let mut members: Vec<&String> = a.cycle.iter().collect();
                    members.sort_unstable();
                    members.iter().copied().eq(cycle.iter())
                };
                if let Some((i, _)) = allow.iter().enumerate().find(exact) {
                    self.allowed.insert(i);
                    continue;
                }
                if modules {
                    self.problems.cyclic.extend(edges_within(graph, &cycle));
                    self.module_cycles.push(report(graph, &cycle));
                } else {
                    self.problems.items.extend(cycle.iter().cloned());
                    self.item_cycles.push(report(graph, &cycle));
                }
            }
        }
        upcalls.retain(|u| {
            let to = |(_, a): &(usize, &Allowed)| matches!(a, Allowed::CallsUp(a) if a.calls_up_to == u.modules.1);
            let allowed = allow.iter().enumerate().find(to).map(|(i, _)| i);
            allowed.inspect(|i| _ = self.allowed.insert(*i)).is_none()
        });
        self.upcalls.extend(upcalls.iter().map(|u| line(&u.caller, &u.callee, &u.at)));
        self.problems.upcalls.extend(upcalls.into_iter().map(|u| u.modules));
        self.modules.extend(module_graph);
        self.uses.extend(uses);
    }

    /// The report of every crate's cycles and calls up, uses of a later layer, and settings that name what is not there.
    fn settle(&mut self, config: &Config) {
        // Cycles apart by a blank line, under one heading for every crate.
        let cycles = [("modules", &self.module_cycles), ("items", &self.item_cycles)];
        for (what, reports) in cycles.into_iter().filter(|(_, r)| !r.is_empty()) {
            self.failures.push(format!(
                "{}\n{}",
                heading(&format!("{what} that depend on each other")),
                reports.join("\n\n")
            ));
        }
        if !self.upcalls.is_empty() {
            let lines = self.upcalls.join("\n");
            let what = heading("functions that call their module's ancestors' free functions");
            self.failures.push(format!("{what}\n{lines}"));
        }
        let later = violations(&self.uses, &config.layers);
        if !later.is_empty() {
            let lines: Vec<String> = later.iter().map(|v| line(v.from, v.to, &v.uses)).collect();
            self.failures.push(format!("{}\n{}", heading("modules that use a later layer"), lines.join("\n")));
        }
        let later: Vec<(String, String)> = later.iter().map(|v| (v.from.to_owned(), v.to.to_owned())).collect();
        self.problems.layers.extend(later);
        let gone = unknown(&config.layers, &self.modules);
        if !gone.is_empty() {
            let gone: Vec<String> = gone.iter().map(|g| format!("  {NAME}{g}{NAME:#}")).collect();
            let what = heading("layers that name no module; fix the acyclic settings");
            self.failures.push(format!("{what}\n{}", gone.join("\n")));
        }
        let (mut cycles, mut calls) = (Vec::new(), Vec::new());
        for (_, allowed) in config.allow.iter().enumerate().filter(|(i, _)| !self.allowed.contains(i)) {
            match allowed {
                Allowed::Cycle(a) => cycles.push(setting(&a.cycle.join(", "), &a.reason)),
                Allowed::CallsUp(a) => calls.push(setting(&a.calls_up_to, &a.reason)),
            }
        }
        for (what, stale) in [("cycles that are no longer cycles", cycles), ("calls up that no function makes", calls)]
        {
            if !stale.is_empty() {
                let stale = stale.join("\n");
                let what = heading(&format!("allowed {what}; remove them from the acyclic settings"));
                self.failures.push(format!("{what}\n{stale}"));
            }
        }
    }
}

/// Prints what `mode` asks for. True if the check finds nothing; an error if it cannot tell.
pub(crate) fn check(mode: &Mode<'_>) -> Result<bool> {
    let metadata = edge::metadata()?;
    let (root, crates, config) = (PathBuf::from(&metadata.workspace_root), crates(&metadata), config(&metadata)?);
    let index = edge::index(&root, metadata.target_directory.as_std_path(), SETTINGS)?;
    let mut sources: Vec<Vec<Document<String>>> = crates.iter().map(|_| Vec::new()).collect();
    let mut others = Vec::new();
    for document in documents(&index) {
        let owners: Vec<usize> = (0..crates.len()).filter(|&k| crates[k].files.contains(&document.path)).collect();
        if owners.is_empty() {
            others.push(document.path);
            continue;
        }
        // A file that two targets load, such as one shared through `#[path]`, is a source of each.
        for &k in &owners {
            sources[k].push(document.clone());
        }
    }
    if let Some((krate, _)) = crates.iter().zip(&sources).find(|(_, s)| s.is_empty()) {
        let count = others.len();
        others.truncate(3);
        bail!(
            "rust-analyzer indexes no file of {} from {}; it indexes {count} other files such as {others:?}",
            krate.package,
            krate.root
        );
    }
    let defined: Vec<BTreeSet<&str>> = sources.iter().map(|s| definitions(s)).collect();
    let mut packages: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for (krate, symbols) in crates.iter().zip(&defined) {
        packages.entry(krate.package.as_str()).or_default().extend(symbols);
    }
    let mut found = Found::default();
    for (k, krate) in crates.iter().enumerate() {
        // The package's other targets share its symbols: what only they define is theirs, as a dependency's is.
        let elsewhere = |s: &str| packages[krate.package.as_str()].contains(s) && !defined[k].contains(s);
        let documents = local(&root, krate, sources[k].clone(), elsewhere)?;
        found.add(graphs(&krate.name, &documents), &config.allow);
    }
    found.settle(&config);
    let clean = found.failures.is_empty();
    match mode {
        // Only the chart, which draws what is wrong, and its report as comments.
        Mode::Mermaid(start) => {
            found.problems.report = found.failures;
            anstream::print!("{}", flowchart(&found.modules, &found.problems, start));
        }
        Mode::Check if clean => {
            anstream::println!(
                "in {}: {PASSED}no cycles between modules or items, no calls up, layers in order{PASSED:#}",
                checked(&crates)
            );
        }
        Mode::Check => anstream::eprintln!("{}", found.failures.join("\n\n")),
    }
    Ok(clean)
}

/// A heading of the report: a kind of problem.
const PROBLEM: Style = AnsiColor::Red.on_default().bold();
/// A module, an item or a setting that a problem names.
const NAME: Style = Style::new().bold();
/// Where a problem is, or why a setting allows it.
const PLACE: Style = Style::new().dimmed();
/// The verdict of a check that finds nothing.
const PASSED: Style = AnsiColor::Green.on_default().bold();

fn heading(what: &str) -> String {
    format!("{PROBLEM}{what}:{PROBLEM:#}")
}

/// A line of the report: `from` uses `to` at `at`.
fn line(from: &str, to: &str, at: &impl fmt::Display) -> String {
    format!("  {NAME}{from}{NAME:#} -> {NAME}{to}{NAME:#} {PLACE}({at}){PLACE:#}")
}

/// A line of the report on a setting, with its reason.
fn setting(what: &str, reason: &str) -> String {
    format!("  {NAME}{what}{NAME:#} {PLACE}({reason}){PLACE:#}")
}

/// What a check that finds nothing went over: the targets by name, or as a count when there are more than
/// [`NAMED_TARGETS`].
fn checked(crates: &[Crate]) -> String {
    if crates.len() <= NAMED_TARGETS {
        let names: Vec<&str> = crates.iter().map(|k| k.name.as_str()).collect();
        return names.join(", ");
    }
    let packages = crates.iter().map(|k| &k.package).collect::<BTreeSet<_>>().len();
    let plural = if packages == 1 { "" } else { "s" };
    format!("{} targets of {packages} package{plural}", crates.len())
}

/// The most targets a check that finds nothing names.
const NAMED_TARGETS: usize = 5;

/// A cycle's shortest loop, each use with where it first happens, and the rest of its knot.
fn report(graph: &Graph, component: &[String]) -> String {
    let cycle = shortest_cycle(graph, component);
    let next = cycle.iter().cycle().skip(1);
    let mut lines: Vec<String> = cycle.iter().zip(next).map(|(from, to)| line(from, to, &graph[*from][*to])).collect();
    let looped: BTreeSet<&str> = cycle.iter().copied().collect();
    let rest: Vec<&str> = component.iter().map(String::as_str).filter(|c| !looped.contains(c)).collect();
    if !rest.is_empty() {
        lines.push(format!("  and in the same knot: {}", rest.join(", ")));
    }
    lines.join("\n")
}

/// The uses between the nodes of a cycle.
fn edges_within(graph: &Graph, component: &[String]) -> Vec<(String, String)> {
    let members: BTreeSet<&String> = component.iter().collect();
    let inside = |node: &String| members.contains(node);
    let edges = component.iter().flat_map(|from| graph[from].keys().filter(|to| inside(to)).map(move |to| (from, to)));
    edges.map(|(from, to)| (from.clone(), to.clone())).collect()
}

/// The symbols that `documents` define.
fn definitions(documents: &[Document<String>]) -> BTreeSet<&str> {
    let occurrences = documents.iter().flat_map(|d| &d.occurrences);
    occurrences.filter(|o| o.definition).map(|o| o.symbol.as_str()).collect()
}

/// Every target of the workspace's packages. The package's library, or else its binary named as the package, or
/// else its first binary, is named as the target; every other target as that one, its kind and its name:
/// `shop_bin_till`, `shop_test_checkout`, `shop_build`.
fn crates(metadata: &Metadata) -> Vec<Crate> {
    // SCIP paths use `/` on every system.
    let relative = |path: &cargo_metadata::camino::Utf8Path| {
        let path = path.strip_prefix(&metadata.workspace_root).map_or_else(|_| path.to_string(), ToString::to_string);
        path.replace('\\', "/")
    };
    let library =
        |t: &&Target| t.kind.iter().any(|k| matches!(k, TargetKind::Lib | TargetKind::RLib | TargetKind::ProcMacro));
    let binary = |t: &&Target| t.kind.contains(&TargetKind::Bin);
    let snake = |name: &str| name.replace('-', "_");
    let mut crates = Vec::new();
    for package in metadata.workspace_packages() {
        let targets = || package.targets.iter();
        let named = || targets().filter(binary).find(|t| t.name == package.name.as_str());
        let main = targets().find(library).or_else(named).or_else(|| targets().find(binary));
        let first = main.map_or_else(|| snake(&package.name), |t| snake(&t.name));
        let main = main.map(|t| &t.src_path);
        // The main target first, then the others in the order of the manifest.
        let ordered =
            targets().filter(|t| Some(&t.src_path) == main).chain(targets().filter(|t| Some(&t.src_path) != main));
        for target in ordered {
            let name = match target.kind.first() {
                _ if Some(&target.src_path) == main => first.clone(),
                Some(TargetKind::CustomBuild) => format!("{first}_build"),
                Some(kind) => format!("{first}_{}_{}", snake(&kind.to_string()), snake(&target.name)),
                None => continue,
            };
            let root = relative(&target.src_path);
            let files = tree::files(&root, |file| edge::source(&metadata.workspace_root.as_std_path().join(file)).ok());
            crates.push(Crate { package: package.name.to_string(), name, root, files });
        }
    }
    crates
}

/// A crate's files with only its own symbols, parsed, and what the source text tells. A symbol `elsewhere` accepts is
/// another target's.
fn local(
    root: &Path,
    krate: &Crate,
    documents: Vec<Document<String>>,
    elsewhere: impl Fn(&str) -> bool,
) -> Result<Vec<Document>> {
    // `rust-analyzer cargo cargo-apy 0.1.0 spec/schema/Schema#`.
    let prefix = format!("rust-analyzer cargo {} ", krate.package);
    let local = |symbol: &str| Some(symbol.strip_prefix(&prefix)?.split_once(' ')?.1.to_owned());
    let mut parsed = Vec::new();
    for Document { path, occurrences } in documents {
        let mut own = Vec::new();
        for o in occurrences {
            if elsewhere(&o.symbol) {
                continue;
            }
            let Some(text) = local(&o.symbol) else { continue };
            let symbol = Symbol::parse(&text)
                .with_context(|| format!("{path}: a symbol that SCIP's grammar does not allow: {text}"))?;
            let Occurrence { range, definition, enclosing, .. } = o;
            own.push(Occurrence { range, symbol, definition, enclosing, place: Place::Outside, foreign: false });
        }
        mark(&mut own, &edge::source(&root.join(&path))?).with_context(|| format!("cannot parse {path}"))?;
        parsed.push(Document { path, occurrences: own });
    }
    Ok(parsed)
}
