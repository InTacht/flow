//! `flow test --coverage`: generated line hits joined to `.ts` / `.tsx`
//! through the bundle source map.

use std::{
    collections::BTreeMap,
    path::Path,
    sync::{Arc, Mutex},
};

use flow_js::LineHits;
use oxc_sourcemap::SourceMap;

/// Hits from one bundle and the source map that names its TypeScript.
pub struct Slice {
    /// The bundle's source map JSON. `None`: generated lines only.
    pub source_map: Option<String>,
    /// 1-based generated line -> executions.
    pub hits: LineHits,
}

#[derive(Clone)]
struct FileLines {
    /// 1-based source line -> executions.
    counts: BTreeMap<u32, u64>,
}

/// The sink engines push slices into while coverage is on.
struct Sink {
    slices: Mutex<Vec<Slice>>,
}

static ACTIVE: Mutex<Option<Arc<Sink>>> = Mutex::new(None);

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poison| poison.into_inner())
}

/// Starts a coverage run. Engines created while it is active record hits.
pub fn activate() {
    *lock(&ACTIVE) = Some(Arc::new(Sink {
        slices: Mutex::new(Vec::new()),
    }));
}

/// Stops recording and returns the slices engines stored.
pub fn deactivate() -> Vec<Slice> {
    let sink = lock(&ACTIVE).take();
    match sink {
        Some(sink) => std::mem::take(&mut *lock(&sink.slices)),
        None => Vec::new(),
    }
}

/// Records `source_map` on this thread's next VM when coverage is active.
pub(crate) fn arm_on_engine(source_map: Option<String>) {
    let Some(sink) = lock(&ACTIVE).clone() else {
        return;
    };
    let hits = LineHits::default();
    lock(&sink.slices).push(Slice {
        source_map,
        hits: hits.clone(),
    });
    flow_js::arm_coverage(hits);
}

/// Writes `lcov.info` and `coverage-summary.json` under `dir`.
/// The string is the one-line summary.
pub fn write(dir: &Path, slices: &[Slice]) -> Result<String, String> {
    let files = merge(slices);
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let lcov_path = dir.join("lcov.info");
    let summary_path = dir.join("coverage-summary.json");
    std::fs::write(&lcov_path, lcov(&files))
        .map_err(|e| format!("{}: {e}", lcov_path.display()))?;
    let (found, hit, summary) = summary_json(&files);
    std::fs::write(&summary_path, &summary)
        .map_err(|e| format!("{}: {e}", summary_path.display()))?;
    Ok(summary_line(found, hit, files.len(), dir))
}

fn summary_line(found: u64, hit: u64, files: usize, dir: &Path) -> String {
    let pct = if found == 0 {
        0.0
    } else {
        (hit as f64) * 100.0 / (found as f64)
    };
    format!(
        "coverage {hit}/{found} lines ({pct:.1}%) in {files} files, {}",
        dir.display()
    )
}

fn merge(slices: &[Slice]) -> BTreeMap<String, FileLines> {
    let mut files: BTreeMap<String, FileLines> = BTreeMap::new();
    for slice in slices {
        let hits = lock(&slice.hits).clone();
        match &slice.source_map {
            Some(json) => map_slice(&mut files, json, &hits),
            None => {
                let mut lines = FileLines {
                    counts: BTreeMap::new(),
                };
                for (line, count) in hits {
                    lines.counts.insert(line, count);
                }
                if !lines.counts.is_empty() {
                    add_file(&mut files, "bundle.js".to_owned(), lines);
                }
            }
        }
    }
    files
}

fn add_file(files: &mut BTreeMap<String, FileLines>, path: String, lines: FileLines) {
    let entry = files.entry(path).or_insert_with(|| FileLines {
        counts: BTreeMap::new(),
    });
    for (line, count) in lines.counts {
        *entry.counts.entry(line).or_insert(0) += count;
    }
}

fn map_slice(files: &mut BTreeMap<String, FileLines>, json: &str, hits: &BTreeMap<u32, u64>) {
    let Ok(map) = SourceMap::from_json_string(json) else {
        return;
    };
    let table = map.generate_lookup_table();
    let mut by_source: BTreeMap<String, FileLines> = BTreeMap::new();
    for token in map.get_tokens() {
        let Some(source_id) = token.get_source_id() else {
            continue;
        };
        let Some(source) = map.get_source(source_id) else {
            continue;
        };
        let path = source_path(source);
        if !is_app_source(&path) {
            continue;
        }
        let src_line = token.get_src_line() + 1;
        let lines = by_source.entry(path).or_insert_with(|| FileLines {
            counts: BTreeMap::new(),
        });
        lines.counts.entry(src_line).or_insert(0);
    }
    let mut seen_gen = BTreeMap::<(String, u32), u32>::new();
    for (&gen_line, &count) in hits {
        if count == 0 || gen_line == 0 {
            continue;
        }
        let index = gen_line - 1;
        let token = map
            .lookup_token(&table, index, 0)
            .or_else(|| map.lookup_token(&table, index, u32::MAX));
        let Some(token) = token else {
            continue;
        };
        let Some(source_id) = token.get_source_id() else {
            continue;
        };
        let Some(source) = map.get_source(source_id) else {
            continue;
        };
        let path = source_path(source);
        if !is_app_source(&path) {
            continue;
        }
        let src_line = token.get_src_line() + 1;
        if seen_gen
            .insert((path.clone(), gen_line), src_line)
            .is_some()
        {
            continue;
        }
        if let Some(lines) = by_source.get_mut(&path) {
            *lines.counts.entry(src_line).or_insert(0) += count;
        }
    }
    for (path, lines) in by_source {
        add_file(files, path, lines);
    }
}

fn source_path(source: &str) -> String {
    source
        .trim_start_matches("file://")
        .trim_start_matches("./")
        .replace('\\', "/")
}

fn is_app_source(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    (lower.ends_with(".ts") || lower.ends_with(".tsx"))
        && !lower.contains("node_modules/")
        && !lower.contains("/.flow/")
}

fn lcov(files: &BTreeMap<String, FileLines>) -> String {
    let mut out = String::new();
    for (path, lines) in files {
        out.push_str("TN:\n");
        out.push_str("SF:");
        out.push_str(path);
        out.push('\n');
        for (line, count) in &lines.counts {
            out.push_str(&format!("DA:{line},{count}\n"));
        }
        let found = lines.counts.len();
        let hit = lines.counts.values().filter(|count| **count > 0).count();
        out.push_str(&format!("LF:{found}\nLH:{hit}\nend_of_record\n"));
    }
    out
}

fn summary_json(files: &BTreeMap<String, FileLines>) -> (u64, u64, String) {
    let mut found = 0u64;
    let mut hit = 0u64;
    let mut list = Vec::new();
    for (path, lines) in files {
        let file_found = lines.counts.len() as u64;
        let file_hit = lines.counts.values().filter(|count| **count > 0).count() as u64;
        found += file_found;
        hit += file_hit;
        list.push(serde_json::json!({
            "path": path,
            "found": file_found,
            "hit": file_hit,
            "pct": pct(file_hit, file_found),
        }));
    }
    let summary = serde_json::json!({
        "lines": { "found": found, "hit": hit, "pct": pct(hit, found) },
        "files": list,
    });
    (
        found,
        hit,
        serde_json::to_string_pretty(&summary).unwrap_or_else(|_| "{}".to_owned()),
    )
}

fn pct(hit: u64, found: u64) -> f64 {
    if found == 0 {
        0.0
    } else {
        ((hit as f64) * 1000.0 / (found as f64)).round() / 10.0
    }
}
