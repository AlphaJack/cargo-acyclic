//! How the cost of `cargo acyclic` grows with the workspace it checks: no shape of `n` items may cost more than `n^1.3`,
//! nor may any of its own functions. Each part of the check has a shape that grows it: one file of `n` products, `n`
//! modules that each use the one before, test targets that hold `n` items between them, `n` modules or items in one
//! cycle, `n` layers, `n` calls up, and the Mermaid chart of a chain and of a cycle.
//!
//! The cost is the count of instructions that the callgrind of Valgrind sees in `cargo-acyclic`, so it is the same on
//! every run. rust-analyzer and cargo run as other processes and are not counted. Each shape runs at each size in a
//! process of its own, side by side, the smallest sizes first. A step steeper than `n^1.8` stops a shape before its
//! larger sizes. Needs `valgrind` and `rust-analyzer` on the path (Linux).

#![expect(clippy::disallowed_methods, reason = "writes the workspaces and runs valgrind")]

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    thread,
};

/// Items in a workspace, each 4 times the one before.
const SIZES: [usize; 3] = [32, 128, 512];
/// The largest `k` in `cost ~ n^k` that a shape or a function may show. n log n fits under it. n^1.5 and n^2 do not.
const MAX_EXPONENT: f64 = 1.3;
/// The largest `k` for a knot whose modules stay on loops while others leave the search: each module's search then
/// walks half the knot. An exact shortest loop takes n searches of n uses at worst, and no known
/// algorithm does better on a graph with few uses.
const WORST_KNOT_EXPONENT: f64 = 2.2;
/// A step this much steeper than its limit stops a shape before its larger sizes.
const STOP_MARGIN: f64 = 0.5;
/// The smallest share of the run, at the largest size, that a function must have to be judged. A function of a few
/// hundred instructions can jump between sizes for reasons that do not grow with the input.
const FLOOR: f64 = 0.005;
/// How many test targets hold the items of [`many_targets`]: one per this many items.
const ITEMS_PER_TARGET: usize = 8;

/// A workspace that grows with `n` and how `cargo acyclic` runs on it.
struct Shape {
    name: &'static str,
    /// Each file's path and text.
    files: fn(usize) -> Vec<(String, String)>,
    /// `[workspace.metadata.acyclic]`.
    settings: fn(usize) -> String,
    /// After `acyclic`.
    args: &'static [&'static str],
    /// 1 for a shape made of problems.
    exit: i32,
    /// The largest `k` its cost and its functions may show.
    limit: f64,
    /// It runs at [`SIZES`] times this: a cost that shows only on large inputs needs them.
    scale: usize,
}

/// A shape checked without settings.
const fn checked(name: &'static str, files: fn(usize) -> Vec<(String, String)>, exit: i32) -> Shape {
    Shape { name, files, settings: |_| String::new(), args: &[], exit, limit: MAX_EXPONENT, scale: 1 }
}

const SHAPES: [Shape; 11] = [
    checked("one_file", one_file, 0),
    checked("many_modules", many_modules, 0),
    checked("many_targets", many_targets, 0),
    checked("module_knot", module_knot, 1),
    checked("module_pairs", module_pairs, 1),
    Shape { limit: WORST_KNOT_EXPONENT, scale: 2, ..checked("hub_knot", hub_knot, 1) },
    checked("item_knot", item_knot, 1),
    checked("upcalls", upcalls, 1),
    Shape { settings: layers, ..checked("layers", many_modules, 0) },
    Shape { args: &["mermaid"], ..checked("mermaid", many_modules, 0) },
    Shape { args: &["mermaid"], ..checked("mermaid_knot", module_knot, 1) },
];

/// Product `i`: a struct that holds `previous`, the path of another product, a method and the free function it calls.
fn product(i: usize, previous: Option<&str>) -> String {
    let previous = previous.map(|p| format!(", pub previous: Option<Box<{p}>>")).unwrap_or_default();
    format!(
        "pub struct Product{i} {{ pub id: u64{previous} }}\n\
         impl Product{i} {{\n    pub fn price(&self) -> u64 {{\n        self.id + rate{i}()\n    }}\n}}\n\
         fn rate{i}() -> u64 {{\n    {i}\n}}\n"
    )
}

/// One module of `n` products, each holding the one before.
fn one_file(n: usize) -> Vec<(String, String)> {
    let catalog: String =
        (0..n).map(|i| product(i, i.checked_sub(1).map(|b| format!("Product{b}")).as_deref())).collect();
    vec![("src/lib.rs".to_owned(), "pub mod catalog;\n".to_owned()), ("src/catalog.rs".to_owned(), catalog)]
}

/// `n` modules of one product each, each product holding the one of the module before.
fn many_modules(n: usize) -> Vec<(String, String)> {
    modules(n, |i| i.checked_sub(1))
}

/// [`many_modules`] with the first product holding the last: one cycle of `n` modules.
fn module_knot(n: usize) -> Vec<(String, String)> {
    modules(n, |i| Some(i.checked_sub(1).unwrap_or(n - 1)))
}

/// `n` modules around two hubs: hub `a` holds every `p` product, each `p` hub `b`, hub `b` every `q` product and each
/// `q` hub `a`. Every loop runs through both hubs, whose names come last, so each `p` module's search walks every `q`
/// module, and its leaving breaks no other loop.
fn hub_knot(n: usize) -> Vec<(String, String)> {
    let half = n / 2 - 1;
    let hub = |side: char| {
        let fields: String =
            (0..half).map(|i| format!("    pub {side}{i}: Option<Box<crate::{side}{i}::Product>>,\n")).collect();
        format!("pub struct Hub {{\n{fields}}}\n")
    };
    let product = |hub: &str| format!("pub struct Product {{\n    pub hub: Option<Box<crate::{hub}::Hub>>,\n}}\n");
    let lib: String = (0..half).map(|i| format!("pub mod p{i};\npub mod q{i};\n")).collect();
    let mut files = vec![
        ("src/lib.rs".to_owned(), format!("pub mod zz_a;\npub mod zz_b;\n{lib}")),
        ("src/zz_a.rs".to_owned(), hub('p')),
        ("src/zz_b.rs".to_owned(), hub('q')),
    ];
    for i in 0..half {
        files.push((format!("src/p{i}.rs"), product("zz_b")));
        files.push((format!("src/q{i}.rs"), product("zz_a")));
    }
    files
}

/// `n` modules in pairs whose products hold each other: `n / 2` cycles of two modules.
fn module_pairs(n: usize) -> Vec<(String, String)> {
    modules(n, |i| Some(i ^ 1))
}

/// `n` modules of one product each, product `i` holding the one of the module `before(i)`.
fn modules(n: usize, before: impl Fn(usize) -> Option<usize>) -> Vec<(String, String)> {
    let lib: String = (0..n).map(|i| format!("pub mod m{i};\n")).collect();
    let modules = (0..n).map(|i| {
        let previous = before(i).map(|b| format!("crate::m{b}::Product{b}"));
        (format!("src/m{i}.rs"), product(i, previous.as_deref()))
    });
    std::iter::once(("src/lib.rs".to_owned(), lib)).chain(modules).collect()
}

/// Each module of [`many_modules`] on a layer of its own, in order.
fn layers(n: usize) -> String {
    let layers: Vec<String> = (0..n).map(|i| format!("\"shop::m{i}\"")).collect();
    format!("layers = [{}]\n", layers.join(", "))
}

/// One file of `n` products, each holding an alias of the next, the last the first: one cycle of `n` items.
fn item_knot(n: usize) -> Vec<(String, String)> {
    let items: String = (0..n)
        .map(|i| {
            format!("pub struct Product{i} {{ pub next: Next{i} }}\npub type Next{i} = Vec<Product{}>;\n", (i + 1) % n)
        })
        .collect();
    vec![("src/lib.rs".to_owned(), "pub mod catalog;\n".to_owned()), ("src/catalog.rs".to_owned(), items)]
}

/// `n` modules whose child module calls their free function.
fn upcalls(n: usize) -> Vec<(String, String)> {
    let lib: String = (0..n).map(|i| format!("pub mod p{i};\n")).collect();
    let call = "pub fn rate() -> u64 {\n    1\n}\npub mod line {\n    pub fn price() -> u64 {\n        super::rate()\n    }\n}\n";
    let modules = (0..n).map(|i| (format!("src/p{i}.rs"), call.to_owned()));
    std::iter::once(("src/lib.rs".to_owned(), lib)).chain(modules).collect()
}

/// A library of one product, and `n` products spread over test targets that each hold it.
fn many_targets(n: usize) -> Vec<(String, String)> {
    let lib = ("src/lib.rs".to_owned(), product(0, None));
    let targets = (0..n.div_ceil(ITEMS_PER_TARGET)).map(|t| {
        let items: String = (0..ITEMS_PER_TARGET)
            .map(|i| {
                format!(
                    "pub struct Line{i}(pub shop::Product0);\nimpl Line{i} {{ fn id(&self) -> u64 {{ self.0.id }} }}\n"
                )
            })
            .collect();
        (format!("tests/t{t}.rs"), items)
    });
    std::iter::once(lib).chain(targets).collect()
}

/// Writes the workspace of `shape` at `n` items, once.
fn workspace(shape: &Shape, n: usize) -> std::io::Result<PathBuf> {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("scaling").join(format!("{}-{n}", shape.name));
    if dir.join("Cargo.lock").exists() {
        return Ok(dir);
    }
    let manifest = format!(
        "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\n\n[workspace.metadata.acyclic]\n{}",
        (shape.settings)(n)
    );
    let lock = "version = 4\n\n[[package]]\nname = \"shop\"\nversion = \"0.1.0\"\n";
    for (path, text) in std::iter::once(("Cargo.toml".to_owned(), manifest)).chain((shape.files)(n)) {
        let path = dir.join(path);
        fs::create_dir_all(path.parent().unwrap_or(&dir))?;
        fs::write(path, text)?;
    }
    // Last: a workspace without it is one that a run broke off.
    fs::write(dir.join("Cargo.lock"), lock)?;
    Ok(dir)
}

/// What one run counted: every instruction, and each function's own.
#[derive(Clone)]
struct Report {
    total: u64,
    functions: BTreeMap<String, u64>,
}

/// One run of `cargo acyclic` under callgrind on `shape` at `n` items. The error says what failed.
fn instructions(shape: &Shape, n: usize) -> Result<Report, String> {
    let dir = workspace(shape, n).map_err(|e| format!("{} at {n}: cannot write the workspace ({e})", shape.name))?;
    let out = dir.join("callgrind.out");
    let run = Command::new("valgrind")
        .args(["--tool=callgrind", &format!("--callgrind-out-file={}", out.display())])
        .args([env!("CARGO_BIN_EXE_cargo-acyclic"), "acyclic"])
        .args(shape.args)
        .current_dir(&dir)
        .output()
        .map_err(|e| format!("valgrind did not start ({e}): install valgrind"))?;
    if run.status.code() != Some(shape.exit) {
        let stderr = String::from_utf8_lossy(&run.stderr);
        let last: Vec<&str> = stderr.lines().rev().take(5).collect();
        return Err(format!("{} at {n}: the run failed ({}): {}", shape.name, run.status, last.join(" | ")));
    }
    let text = fs::read_to_string(&out).map_err(|e| format!("{} at {n}: no callgrind report ({e})", shape.name))?;
    let total = text.lines().find_map(|l| l.strip_prefix("totals:")).and_then(|t| t.split_whitespace().next());
    let total = total.and_then(|t| t.parse().ok()).ok_or_else(|| format!("{} at {n}: no totals", shape.name))?;
    Ok(Report { total, functions: own_costs(&text) })
}

/// Each function's own count in a callgrind report. `fn=` starts the lines of a function and `cfn=` names the one it
/// calls: both may give a name to an id, `fn=(7) name`, which later lines use alone, `fn=(7)`. A line of cost is a
/// position and then the count. The line after `calls=` is the cost of that call, the callee's, and is left out.
fn own_costs(text: &str) -> BTreeMap<String, u64> {
    let (mut names, mut costs) = (BTreeMap::new(), BTreeMap::new());
    let (mut current, mut callee_next) = (None, false);
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("fn=") {
            current = Some(named(&mut names, rest));
        } else if let Some(rest) = line.strip_prefix("cfn=") {
            named(&mut names, rest);
        } else if line.starts_with("calls=") {
            callee_next = true;
        } else if line.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '+' | '-' | '*')) {
            let count = line.split_whitespace().nth(1).and_then(|c| c.parse::<u64>().ok());
            if !std::mem::take(&mut callee_next)
                && let (Some(function), Some(count)) = (&current, count)
            {
                *costs.entry(String::clone(function)).or_insert(0) += count;
            }
        }
    }
    costs
}

/// The name of `(id) name` or `(id)`: a name given here is kept for its id.
fn named(names: &mut BTreeMap<String, String>, compressed: &str) -> String {
    let Some((id, rest)) = compressed.strip_prefix('(').and_then(|r| r.split_once(')')) else {
        return compressed.to_owned();
    };
    if !rest.trim().is_empty() {
        names.insert(id.to_owned(), rest.trim().to_owned());
    }
    names.get(id).cloned().unwrap_or_else(|| compressed.to_owned())
}

/// `k` in `y ~ x^k` between two points.
fn exponent((x0, y0): (f64, f64), (x1, y1): (f64, f64)) -> f64 {
    (y1 / y0).log(x1 / x0)
}

/// A count as a float: the counts here are far below 2^52.
#[expect(clippy::cast_precision_loss, reason = "counts here are far below 2^52, where f64 is exact")]
const fn float(count: u64) -> f64 {
    count as f64
}

/// The steepest step of `counts`, one per size, over the sizes that ran with a count above zero.
fn steepest(counts: &[Option<u64>]) -> f64 {
    let points: Vec<(f64, f64)> =
        SIZES.iter().zip(counts).filter_map(|(&n, c)| Some((float(n as u64), float((*c)?)))).collect();
    points.windows(2).filter(|p| p[0].1 > 0.0 && p[1].1 > 0.0).map(|p| exponent(p[0], p[1])).fold(0.0, f64::max)
}

/// Does `function` belong to cargo-acyclic? A trait method of one of its types looks like `<cargo_acyclic::...>`.
fn own(function: &str) -> bool {
    function.strip_prefix('<').unwrap_or(function).starts_with("cargo_acyclic::")
}

/// Runs every shape at every size, a size at a time with its shapes side by side. A shape whose last step was steeper
/// than its limit and [`STOP_MARGIN`] skips the larger sizes.
fn counted() -> Vec<Vec<Result<Report, String>>> {
    let mut runs: Vec<Vec<Result<Report, String>>> = SHAPES.iter().map(|_| Vec::new()).collect();
    let cores = thread::available_parallelism().map_or(1, std::num::NonZero::get);
    for n in SIZES {
        let going: Vec<usize> = (0..SHAPES.len())
            .filter(|&k| {
                let totals: Vec<Option<u64>> =
                    runs[k].iter().map_while(|r| r.as_ref().ok()).map(|r| Some(r.total)).collect();
                totals.len() == runs[k].len() && steepest(&totals) <= SHAPES[k].limit + STOP_MARGIN
            })
            .collect();
        // One run a core: each holds callgrind and a rust-analyzer, which together fill the memory of a small machine.
        for batch in going.chunks(cores) {
            let reports: Vec<(usize, Result<Report, String>)> = thread::scope(|scope| {
                #[expect(clippy::needless_collect, reason = "every run starts before the first is joined")]
                let threads: Vec<_> = batch
                    .iter()
                    .map(|&k| (k, scope.spawn(move || instructions(&SHAPES[k], n * SHAPES[k].scale))))
                    .collect();
                threads
                    .into_iter()
                    .map(|(k, t)| (k, t.join().unwrap_or_else(|_| Err("the run panicked".to_owned()))))
                    .collect()
            });
            for (k, report) in reports {
                runs[k].push(report);
            }
        }
    }
    runs
}

fn main() -> ExitCode {
    let runs = counted();
    // A row is a bench and its cells, or the error of the run above it.
    let mut rows: Vec<Result<[String; 5], String>> = Vec::new();
    let row = |name: &str, k: String, limit: f64, minstr: String, result: &str| {
        Ok([name.to_owned(), k, format!("{limit:.1}"), minstr, result.to_owned()])
    };
    let mut failed = false;
    for (shape, runs) in SHAPES.iter().zip(&runs) {
        let reports: Vec<&Report> = runs.iter().map_while(|r| r.as_ref().ok()).collect();
        let error = runs.iter().find_map(|r| r.as_ref().err());
        let totals: Vec<Option<u64>> = reports.iter().map(|r| Some(r.total)).collect();
        let k = steepest(&totals);
        let stopped = reports.len() < SIZES.len();
        let result = match (error, stopped) {
            (Some(_), _) => "error",
            (None, true) => "stopped",
            (None, false) if k > shape.limit => "FAIL",
            (None, false) => "ok",
        };
        failed |= stopped || k > shape.limit;
        let last = reports.last().map_or(0, |r| r.total);
        rows.push(row(shape.name, format!("{k:.2}"), shape.limit, format!("{:.1}", float(last) / 1e6), result));
        if let Some(why) = error {
            rows.push(Err(why.clone()));
        }
        let Some(largest) = reports.last() else { continue };
        for (function, &count) in &largest.functions {
            let share = float(count) / float(largest.total.max(1));
            if share < FLOOR || !own(function) {
                continue;
            }
            let counts: Vec<Option<u64>> = reports.iter().map(|r| r.functions.get(function).copied()).collect();
            let k = steepest(&counts);
            if k > shape.limit {
                failed = true;
                rows.push(row(
                    &format!("  {function}"),
                    format!("{k:.2}"),
                    shape.limit,
                    format!("{:.1}", float(count) / 1e6),
                    "FAIL",
                ));
            }
        }
    }
    let width = rows.iter().flatten().map(|[name, ..]| name.len()).max().unwrap_or_default();
    println!("{:<width$} {:>5} {:>5} {:>9}  result", "bench", "n^k", "max", "Minstr");
    for row in rows {
        match row {
            Ok([name, k, max, minstr, result]) => println!("{name:<width$} {k:>5} {max:>5} {minstr:>9}  {result}"),
            Err(why) => println!("{why}"),
        }
    }
    if failed {
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
