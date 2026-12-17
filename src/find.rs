//! File search for the find bar: an index of the files under your home
//! folder, built in the background, ranked by `fzf --filter` (or by the
//! launcher's own matcher when fzf is missing).

use std::{
    collections::VecDeque,
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Command, Stdio},
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

const MAX_FILES: usize = 300_000;
pub const MAX_RESULTS: usize = 30;
/// Folders that are never worth searching.
const SKIP: [&str; 12] = [
    "node_modules",
    "target",
    "__pycache__",
    "venv",
    "Library",
    "snap",
    "dist",
    "build",
    "vendor",
    "go",
    "Trash",
    "site-packages",
];

pub struct Finder {
    pub root: PathBuf,
    files: Arc<RwLock<Vec<String>>>,
    indexing: Arc<AtomicBool>,
    indexed_at: Option<Instant>,
    generation: Arc<AtomicUsize>,
    results: Arc<Mutex<(String, Vec<String>)>>,
    asked: String,
    notify: mpsc::Sender<()>,
}

impl Finder {
    pub fn new(notify: mpsc::Sender<()>) -> Self {
        let root = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/"));
        Finder {
            root,
            files: Arc::default(),
            indexing: Arc::default(),
            indexed_at: None,
            generation: Arc::default(),
            results: Arc::default(),
            asked: String::new(),
            notify,
        }
    }

    /// (Re)build the index in the background, at most every 30 seconds.
    pub fn refresh(&mut self) {
        if self.indexing.load(Ordering::Relaxed)
            || self
                .indexed_at
                .is_some_and(|t| t.elapsed() < Duration::from_secs(30))
        {
            return;
        }
        self.indexed_at = Some(Instant::now());
        self.indexing.store(true, Ordering::Relaxed);
        let (root, files, indexing, notify) = (
            self.root.clone(),
            self.files.clone(),
            self.indexing.clone(),
            self.notify.clone(),
        );
        thread::spawn(move || {
            let list = walk(&root);
            *files.write().unwrap() = list;
            indexing.store(false, Ordering::Relaxed);
            let _ = notify.send(());
        });
        self.asked.clear(); // search again once the new index is in
    }

    pub fn file_count(&self) -> usize {
        self.files.read().map_or(0, |f| f.len())
    }

    pub fn indexing(&self) -> bool {
        self.indexing.load(Ordering::Relaxed)
    }

    /// Start a search for `query` unless it is the one already asked.
    pub fn search(&mut self, query: &str) {
        let query = query.trim().to_string();
        if query == self.asked && !(self.indexing() && self.file_count() == 0) {
            return;
        }
        self.asked = query.clone();
        let generation = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        if query.chars().count() < 2 {
            *self.results.lock().unwrap() = (query, Vec::new());
            return;
        }
        let (files, results, current, notify) = (
            self.files.clone(),
            self.results.clone(),
            self.generation.clone(),
            self.notify.clone(),
        );
        thread::spawn(move || {
            let ranked = match crate::tools::find("fzf") {
                Some(fzf) => {
                    fzf_filter(&fzf, &query, &files).unwrap_or_else(|| own_filter(&query, &files))
                }
                None => own_filter(&query, &files),
            };
            // a newer search may have started meanwhile: keep only the latest
            if current.load(Ordering::Relaxed) == generation {
                *results.lock().unwrap() = (query, ranked);
                let _ = notify.send(());
            }
        });
    }

    /// The latest results (they may be for a slightly older query).
    pub fn results(&self) -> Vec<String> {
        self.results.lock().map(|r| r.1.clone()).unwrap_or_default()
    }

    pub fn path(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }
}

/// Files under `root`, breadth first, skipping hidden and bulky folders.
fn walk(root: &PathBuf) -> Vec<String> {
    let mut out = Vec::new();
    let mut queue = VecDeque::from([(root.clone(), 0usize)]);
    while let Some((dir, depth)) = queue.pop_front() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut subdirs = Vec::new();
        for e in entries.flatten() {
            let name = e.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.') {
                continue;
            }
            let Ok(kind) = e.file_type() else { continue }; // symlinks are not followed
            if kind.is_dir() {
                if depth < 12 && !SKIP.contains(&name.as_ref()) {
                    subdirs.push(e.path());
                }
            } else if kind.is_file()
                && let Ok(rel) = e.path().strip_prefix(root)
            {
                out.push(rel.to_string_lossy().into_owned());
                if out.len() >= MAX_FILES {
                    return out;
                }
            }
        }
        subdirs.sort();
        queue.extend(subdirs.into_iter().map(|d| (d, depth + 1)));
    }
    out
}

fn fzf_filter(fzf: &PathBuf, query: &str, files: &RwLock<Vec<String>>) -> Option<Vec<String>> {
    let mut child = Command::new(fzf)
        .args(["--filter", query, "--scheme=path"])
        .env_remove("FZF_DEFAULT_OPTS")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let input = files.read().ok()?.join("\n");
    let mut stdin = child.stdin.take()?;
    let writer = thread::spawn(move || {
        let _ = stdin.write_all(input.as_bytes());
    });
    let out: Vec<String> = BufReader::new(child.stdout.take()?)
        .lines()
        .map_while(Result::ok)
        .take(MAX_RESULTS)
        .collect();
    let _ = child.kill();
    let _ = child.wait();
    let _ = writer.join();
    Some(out)
}

/// Without fzf: the launcher's matcher, preferring hits in the file name.
fn own_filter(query: &str, files: &RwLock<Vec<String>>) -> Vec<String> {
    let files = files.read().unwrap();
    let mut scored: Vec<(i32, &String)> = files
        .iter()
        .filter_map(|f| {
            let (s, _) = crate::fuzzy(query, f)?;
            let name = f.rsplit('/').next().unwrap_or(f);
            let bonus = crate::fuzzy(query, name).map_or(0, |(n, _)| n + 20);
            Some((s + bonus - f.len() as i32 / 8, f))
        })
        .collect();
    scored.sort_by_key(|b| std::cmp::Reverse(b.0));
    scored
        .into_iter()
        .take(MAX_RESULTS)
        .map(|(_, f)| f.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walks_and_filters() {
        let dir = std::env::temp_dir().join(format!("tuidesk-find-{}", std::process::id()));
        for p in [
            "src/main.rs",
            "src/app.py",
            ".git/config",
            "node_modules/x.js",
            "docs/readme.md",
        ] {
            let f = dir.join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, "x").unwrap();
        }
        let mut found = walk(&dir);
        found.sort();
        assert_eq!(found, vec!["docs/readme.md", "src/app.py", "src/main.rs"]);
        let files = RwLock::new(found);
        assert_eq!(own_filter("app", &files)[0], "src/app.py");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
