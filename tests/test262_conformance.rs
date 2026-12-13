//! Suite de conformité JavaScript basée sur `tc39/test262` (0 dépendance externe).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use navigateur::dom::Document;
use navigateur::js::{JsParser, JsRuntime, NoopHost};

const TEST262_PRELUDE: &str = r#"
function Test262Error(message) {
    return { name: "Test262Error", message: message || "" };
}
function assert(mustBeTrue, message) {
    if (mustBeTrue !== true) {
        throw Test262Error(message || "Expected true");
    }
}
assert.sameValue = function(actual, expected, message) {
    if (actual !== expected) {
        if (actual !== actual && expected !== expected) return;
        throw Test262Error(message || ("Expected sameValue"));
    }
};
assert.notSameValue = function(actual, unexpected, message) {
    if (actual === unexpected) {
        throw Test262Error(message || "Expected notSameValue");
    }
};
assert.throws = function(expectedErrorConstructor, func, message) {
    let threw = false;
    try {
        func();
    } catch (e) {
        threw = true;
    }
    if (!threw) {
        throw Test262Error(message || "Expected function to throw");
    }
};
"#;

struct Frontmatter {
    is_negative: bool,
    skip: bool,
}

fn parse_frontmatter(src: &str) -> Frontmatter {
    let mut fm = Frontmatter {
        is_negative: false,
        skip: false,
    };
    let Some(start) = src.find("/*---") else {
        return fm;
    };
    let Some(end_rel) = src[start..].find("---*/") else {
        return fm;
    };
    let yaml = &src[start + 5..start + end_rel];
    if yaml.contains("\nnegative:") || yaml.starts_with("negative:") {
        fm.is_negative = true;
    }
    if yaml.contains("module") || yaml.contains("async") || yaml.contains("raw") {
        fm.skip = true;
    }
    fm
}

fn collect_js_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_js_files(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("js")
            && !path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.contains("FIXTURE"))
        {
            out.push(path);
        }
    }
}

#[test]
fn run_test262_conformance_suite() {
    let base = Path::new(
        "/Users/harpepluie/.gemini/antigravity/brain/0480702f-d7aa-41ff-8fbb-bc5d2e68b7e9/scratch/test262/test",
    );
    if !base.exists() {
        eprintln!("test262 absent, skip");
        return;
    }

    let mut files = Vec::new();
    collect_js_files(base, &mut files);
    files.sort();

    let mut passed = 0usize;
    let mut total = 0usize;
    let mut by_category: BTreeMap<String, (usize, usize)> = BTreeMap::new();

    let prelude_prog = JsParser::parse(TEST262_PRELUDE).unwrap();

    for (idx, file) in files.iter().enumerate() {
        let Ok(src) = fs::read_to_string(file) else {
            continue;
        };
        if idx % 500 == 0 {
            eprintln!("... progress {idx}/{}", files.len());
        }
        let fm = parse_frontmatter(&src);
        if fm.skip {
            continue;
        }
        total += 1;

        let rel = file.strip_prefix(base).unwrap_or(file);
        let cat = rel
            .iter()
            .take(2)
            .filter_map(|s| s.to_str())
            .collect::<Vec<_>>()
            .join("/");
        let entry = by_category.entry(cat).or_insert((0, 0));
        entry.1 += 1;

        let mut rt = JsRuntime::new(Document::new());
        rt.vm.max_steps = Some(20_000);
        rt.vm.max_heap_objects = Some(20_000);
        let mut noop = NoopHost;
        let ok = if rt.vm.execute(&prelude_prog, &mut noop).is_err() {
            false
        } else {
            let res = rt.run_script(&src);
            if fm.is_negative {
                res.is_err()
            } else {
                res.is_ok()
            }
        };

        if ok {
            passed += 1;
            entry.0 += 1;
        }
    }

    for (cat, (p, t)) in &by_category {
        eprintln!("  test262 [{cat}]: {p}/{t}");
    }
    eprintln!("JS CONFORMANCE (test262 subset): {passed}/{total}");
    assert!(total > 0 && passed > 0);
}
