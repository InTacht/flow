//! The languages an app's own code is written in: TypeScript only.
//!
//! An app's entry and the modules it imports from its own directory are
//! TypeScript (`.ts`, `.tsx`). JavaScript is the runtime's target, not an
//! app's authoring language: it is accepted from packages under
//! `node_modules/` and from what flow generates (`.flow/`), never from an
//! app's own sources.

use std::path::{Path, PathBuf};

/// The extensions of a TypeScript module.
const TYPESCRIPT: &[&str] = &["ts", "tsx"];

/// The extensions of a JavaScript module.
const JAVASCRIPT: &[&str] = &["js", "jsx", "mjs", "cjs"];

/// The directories whose JavaScript is allowed: the packages an app imports
/// from (`node_modules/`) and what flow generates (`.flow/`).
const ALLOWED_JAVASCRIPT: &[&str] = &["node_modules", ".flow"];

/// Whether `path` names a TypeScript file.
pub(crate) fn is_typescript(path: &Path) -> bool {
    extension(path).is_some_and(|e| TYPESCRIPT.iter().any(|t| e.eq_ignore_ascii_case(t)))
}

/// Whether `path` names a JavaScript file.
pub(crate) fn is_javascript(path: &Path) -> bool {
    extension(path).is_some_and(|e| JAVASCRIPT.iter().any(|j| e.eq_ignore_ascii_case(j)))
}

/// The app's own JavaScript module `id` is: a resolved JavaScript file in
/// the app's directory `app`, under no package (`node_modules/`) and
/// nothing flow generated (`.flow/`). Returns its real path, or none when
/// the module may be JavaScript.
pub(crate) fn own_javascript(app: &Path, id: &str) -> Option<PathBuf> {
    let path = Path::new(id);
    if !is_javascript(path) {
        return None;
    }
    // Real, so a package linked into the app is judged by where it is.
    let real = dunce::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    if real
        .components()
        .any(|c| ALLOWED_JAVASCRIPT.iter().any(|d| c.as_os_str() == *d))
    {
        return None;
    }
    real.starts_with(app).then_some(real)
}

fn extension(path: &Path) -> Option<&str> {
    path.extension().and_then(|e| e.to_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(name: &str) -> PathBuf {
        PathBuf::from(name)
    }

    #[test]
    fn typescript_files_are_typescript() {
        for name in ["App.tsx", "App.ts", "app.TSX", "types.d.ts"] {
            assert!(is_typescript(&path(name)), "{name}");
        }
        for name in ["App.js", "App.jsx", "App.mjs", "App.cjs", "App.json", "App"] {
            assert!(!is_typescript(&path(name)), "{name}");
        }
    }

    #[test]
    fn javascript_files_are_javascript() {
        for name in ["App.js", "App.jsx", "App.mjs", "App.cjs"] {
            assert!(is_javascript(&path(name)), "{name}");
        }
        for name in ["App.ts", "App.tsx", "App.json", "App"] {
            assert!(!is_javascript(&path(name)), "{name}");
        }
    }

    #[test]
    fn an_apps_own_javascript_is_javascript_the_rest_is_not() {
        let app = Path::new("/app");
        for name in [
            "src/helper.js",
            "src/helper.jsx",
            "src/helper.mjs",
            "src/helper.cjs",
        ] {
            assert!(
                own_javascript(app, &format!("/app/{name}")).is_some(),
                "{name}"
            );
        }
        // A package's JavaScript, and what flow generated.
        assert!(own_javascript(app, "/app/node_modules/pkg/index.js").is_none());
        assert!(own_javascript(app, "/app/.flow/test/a.test.ts.run.js").is_none());
        // Outside the app's directory, and not JavaScript.
        assert!(own_javascript(app, "/other/helper.js").is_none());
        assert!(own_javascript(app, "/app/src/helper.ts").is_none());
    }
}
