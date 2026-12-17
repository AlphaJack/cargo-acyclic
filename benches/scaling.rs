//! How the cost of `cargo acyclic` grows with the workspace it checks: no shape of `n` items may cost more than `n^1.3`,
//! nor may any of its own functions. The shapes: one file of `n` products, `n` modules that each use the one before,
//! and test targets that hold `n` items between them.
//!
//! The cost is the count of instructions that the callgrind of Valgrind sees in `cargo-acyclic`, so it is the same on
//! every run. rust-analyzer and cargo run as other processes and are not counted. Each shape runs at each size in a
//! process of its own, side by side, the smallest sizes first. A step steeper than `n^1.8` stops a shape before its
//! larger sizes. Needs `valgrind` and `rust-analyzer` on the path (Linux).

#![expect(clippy::disallowed_methods, reason = "writes the workspaces and runs valgrind")]

use std::{
    collections::BTreeMap,
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    thread,
};

/// Items in a workspace, each 4 times the one before.
const SIZES: [usize; 3] = [128, 512, 2048];
/// The largest `k` in `cost ~ n^k` that a shape or a function may show. n log n fits under it. n^1.5 and n^2 do not.
const MAX_EXPONENT: f64 = 1.3;
/// A step this steep stops a shape before its larger sizes: it is quadratic apart from fixed costs.
const STOP_EXPONENT: f64 = 1.8;
/// The smallest share of the run, at the largest size, that a function must have to be judged. A function of a few
/// hundred instructions can jump between sizes for reasons that do not grow with the input.
const FLOOR: f64 = 0.005;
/// How many test targets hold the items of [`many_targets`]: one per this many items.
const ITEMS_PER_TARGET: usize = 8;

/// A workspace that grows with `n`: each file's path and text.
struct Shape {
    name: &'static str,
    files: fn(usize) -> Vec<(String, String)>,
}

const SHAPES: [Shape; 3] = [
    Shape { name: "one_file", files: one_file },
    Shape { name: "many_modules", files: many_modules },
    Shape { name: "many_targets", files: many_targets },
];

/// Product `i`: a struct that holds the one before, a method and the free function it calls. `prefix` is the path to
/// the module of the one before.
fn product(i: usize, prefix: &str) -> String {
    let previous = match i.checked_sub(1) {
        Some(before) => format!(", pub previous: Option<Box<{prefix}Product{before}>>"),
        None => String::new(),
    };
    format!(
        "pub struct Product{i} {{ pub id: u64{previous} }}\n\
         impl Product{i} {{\n    pub fn price(&self) -> u64 {{\n        self.id + rate{i}()\n    }}\n}}\n\
         fn rate{i}() -> u64 {{\n    {i}\n}}\n"
    )
}

/// One module of `n` products, each holding the one before.
fn one_file(n: usize) -> Vec<(String, String)> {
    let catalog: String = (0..n).map(|i| product(i, "")).collect();
    vec![("src/lib.rs".to_owned(), "pub mod catalog;\n".to_owned()), ("src/catalog.rs".to_owned(), catalog)]
}

/// `n` modules of one product each, each product holding the one of the module before.
fn many_modules(n: usize) -> Vec<(String, String)> {
    let lib: String = (0..n).map(|i| format!("pub mod m{i};\n")).collect();
    let modules = (0..n).map(|i| {
        let prefix = i.checked_sub(1).map(|b| format!("crate::m{b}::")).unwrap_or_default();
        (format!("src/m{i}.rs"), product(i, &prefix))
    });
    std::iter::once(("src/lib.rs".to_owned(), lib)).chain(modules).collect()
}

/// A library of one product, and `n` products spread over test targets that each hold it.
fn many_targets(n: usize) -> Vec<(String, String)> {
    let lib = ("src/lib.rs".to_owned(), product(0, ""));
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
    let manifest = "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\n";
    let lock = "version = 4\n\n[[package]]\nname = \"shop\"\nversion = \"0.1.0\"\n";
    for (path, text) in std::iter::once(("Cargo.toml".to_owned(), manifest.to_owned())).chain((shape.files)(n)) {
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
        .current_dir(&dir)
        .output()
        .map_err(|e| format!("valgrind did not start ({e}): install valgrind"))?;
    if !run.status.success() {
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
/// than [`STOP_EXPONENT`] skips the larger sizes.
fn counted() -> Vec<Vec<Result<Report, String>>> {
    let mut runs: Vec<Vec<Result<Report, String>>> = SHAPES.iter().map(|_| Vec::new()).collect();
    for n in SIZES {
        let going: Vec<usize> = (0..SHAPES.len())
            .filter(|&k| {
                let totals: Vec<Option<u64>> =
                    runs[k].iter().map_while(|r| r.as_ref().ok()).map(|r| Some(r.total)).collect();
                totals.len() == runs[k].len() && steepest(&totals) <= STOP_EXPONENT
            })
            .collect();
        let reports: Vec<(usize, Result<Report, String>)> = thread::scope(|scope| {
            #[expect(clippy::needless_collect, reason = "every run starts before the first is joined")]
            let threads: Vec<_> =
                going.iter().map(|&k| (k, scope.spawn(move || instructions(&SHAPES[k], n)))).collect();
            threads
                .into_iter()
                .map(|(k, t)| (k, t.join().unwrap_or_else(|_| Err("the run panicked".to_owned()))))
                .collect()
        });
        for (k, report) in reports {
            runs[k].push(report);
        }
    }
    runs
}

fn main() -> ExitCode {
    let runs = counted();
    let mut table = format!("k may be at most {MAX_EXPONENT}; stopped: a step was steeper than k = {STOP_EXPONENT}\n");
    let mut failed = false;
    for (shape, runs) in SHAPES.iter().zip(&runs) {
        let mut reports = Vec::new();
        for run in runs {
            match run {
                Ok(report) => reports.push(report.clone()),
                Err(why) => {
                    eprintln!("{why}");
                    return ExitCode::FAILURE;
                }
            }
        }
        let totals: Vec<Option<u64>> = reports.iter().map(|r| Some(r.total)).collect();
        let k = steepest(&totals);
        let stopped = reports.len() < SIZES.len();
        let result = if stopped {
            "stopped"
        } else if k > MAX_EXPONENT {
            "FAIL"
        } else {
            "ok"
        };
        failed |= stopped || k > MAX_EXPONENT;
        let last = reports.last().map_or(0, |r| r.total);
        writeln!(table, "{:<13} n^{k:.2} {:>9.1} Minstr  {result}", shape.name, float(last) / 1e6).ok();
        let Some(largest) = reports.last() else { continue };
        for (function, &count) in &largest.functions {
            let share = float(count) / float(largest.total.max(1));
            if share < FLOOR || !own(function) {
                continue;
            }
            let counts: Vec<Option<u64>> = reports.iter().map(|r| r.functions.get(function).copied()).collect();
            let k = steepest(&counts);
            if k > MAX_EXPONENT {
                failed = true;
                writeln!(table, "  {function}: n^{k:.2}, {:.1}% of the run", share * 100.0).ok();
            }
        }
    }
    print!("{table}");
    if failed {
        println!("cost grows faster than n^{MAX_EXPONENT}: see the shapes and functions above");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
