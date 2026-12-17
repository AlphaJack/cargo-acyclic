//! The edge: every program the check runs and every file it reads or writes goes through here. `clippy.toml` bans
//! the direct calls everywhere else.

use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, ErrorKind, IsTerminal},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc::{self, RecvTimeoutError},
    thread,
    time::{Duration, Instant, SystemTime},
};

use anyhow::{Context, Result, bail};

/// What `cargo metadata` says of the workspace around the current folder, without its dependencies.
#[expect(clippy::disallowed_methods, reason = "the edge runs cargo")]
pub(crate) fn metadata() -> Result<cargo_metadata::Metadata> {
    cargo_metadata::MetadataCommand::new().no_deps().exec().context("cannot run cargo metadata")
}

/// rust-analyzer's SCIP index of the workspace at `root`, with `settings` as its configuration, kept in `target`'s
/// `acyclic` folder under a name of its own: workspaces may share `target`, as `CARGO_TARGET_DIR` makes them. It is
/// reused while every file under `root` keeps its size and modification time, as cargo decides what to rebuild.
/// `target` and `.git` do not count.
#[expect(clippy::disallowed_methods, reason = "the edge runs rust-analyzer and keeps its files")]
pub(crate) fn index(root: &Path, target: &Path, settings: &str) -> Result<Vec<u8>> {
    let mut workspace = DefaultHasher::new();
    root.hash(&mut workspace);
    let dir = target.join("acyclic").join(format!("{:016x}", workspace.finish()));
    fs::create_dir_all(&dir)?;
    let (config, index, stamp) = (dir.join("config.json"), dir.join("index.scip"), dir.join("stamp"));
    let version = Command::new("rust-analyzer")
        .arg("--version")
        .output()
        .context("cannot run rust-analyzer (rustup component add rust-analyzer)")?;
    let mut files = Vec::new();
    walk(root, target, &mut files)?;
    files.sort_unstable();
    let mut hasher = DefaultHasher::new();
    (env!("CARGO_PKG_VERSION"), settings, version.stdout, files).hash(&mut hasher);
    let key = format!("{:016x}", hasher.finish());
    if fs::read_to_string(&stamp).is_ok_and(|s| s == key)
        && let Ok(bytes) = fs::read(&index)
    {
        return Ok(bytes);
    }
    if let Err(e) = fs::remove_file(&stamp)
        && e.kind() != ErrorKind::NotFound
    {
        return Err(e.into());
    }
    fs::write(&config, settings)?;
    let seconds = dir.join("seconds");
    let last = fs::read_to_string(&seconds).ok().and_then(|s| s.trim().parse().ok());
    let child = Command::new("rust-analyzer")
        .arg("scip")
        .arg(root)
        .arg("--output")
        .arg(&index)
        .arg("--config-path")
        .arg(&config)
        .arg("--exclude-vendored-libraries")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context("cannot run rust-analyzer (rustup component add rust-analyzer)")?;
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || sender.send(child.wait_with_output()));
    let (start, terminal) = (Instant::now(), io::stderr().is_terminal());
    let out = loop {
        match receiver.recv_timeout(Duration::from_millis(500)) {
            Ok(out) => break out?,
            Err(RecvTimeoutError::Timeout) if terminal => {
                eprint!("\r\x1b[2K{}", progress(start.elapsed().as_secs(), last));
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => bail!("lost rust-analyzer while it indexed"),
        }
    };
    if terminal {
        eprint!("\r\x1b[2K");
    }
    if !out.status.success() {
        bail!("rust-analyzer failed: {}", String::from_utf8_lossy(&out.stderr));
    }
    fs::write(&seconds, start.elapsed().as_secs().to_string())?;
    fs::write(&stamp, key)?;
    Ok(fs::read(&index)?)
}

/// The line shown while rust-analyzer indexes: the seconds so far, and those left if the last index took `last`.
fn progress(elapsed: u64, last: Option<u64>) -> String {
    let line = format!("Indexing the workspace with rust-analyzer: {elapsed}s");
    match last {
        Some(last) if elapsed < last => format!("{line}, about {}s left", last - elapsed),
        Some(last) => format!("{line}, longer than the last index ({last}s)"),
        None => format!("{line}; later runs reuse the index until a file changes"),
    }
}

/// Each file under `dir` but `target` and `.git`, with its size and modification time.
fn walk(dir: &Path, target: &Path, files: &mut Vec<(PathBuf, u64, SystemTime)>) -> Result<()> {
    for entry in fs::read_dir(dir).with_context(|| format!("cannot list {}", dir.display()))? {
        let entry = entry?;
        let path = entry.path();
        if path == target || entry.file_name() == ".git" {
            continue;
        }
        if entry.file_type()?.is_dir() {
            walk(&path, target, files)?;
        } else {
            let metadata = entry.metadata()?;
            files.push((path, metadata.len(), metadata.modified()?));
        }
    }
    Ok(())
}

/// A source file's text.
#[expect(clippy::disallowed_methods, reason = "the edge reads files")]
pub(crate) fn source(path: &Path) -> Result<String> {
    fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::progress;

    #[test]
    fn progress_counts_down_from_the_last_index() {
        let line = "Indexing the workspace with rust-analyzer: 20s";
        assert_eq!(progress(20, Some(58)), format!("{line}, about 38s left"));
        assert_eq!(progress(20, Some(15)), format!("{line}, longer than the last index (15s)"));
        assert_eq!(progress(20, None), format!("{line}; later runs reuse the index until a file changes"));
    }
}
