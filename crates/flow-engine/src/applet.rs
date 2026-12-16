//! Loads the source `<AppletHost>` evaluates.
//!
//! A `.tsx` / `.jsx` / `.ts` / `.js` path is bundled on the engine thread.
//! A `.fpkg` is opened with the package's own signature (a project-local
//! applet, not an OTA install). The package's declared capabilities travel
//! with the source so the isolate can narrow to them.

use std::{path::Path, rc::Rc};

use flow_js::{Loader, Program};
use flow_kernel::access::Capabilities;

/// The loader installed on every JS engine.
pub(crate) fn loader() -> Loader {
    Rc::new(load)
}

fn load(path: &Path) -> Result<Program, String> {
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|err| err.to_string())?
            .join(path)
    };
    let extension = path.extension().and_then(|ext| ext.to_str()).unwrap_or("");
    if extension == "fpkg" {
        let bytes = std::fs::read(&path).map_err(|err| format!("{}: {err}", path.display()))?;
        let package = flow_package::load_signed(&bytes).map_err(|err| err.to_string())?;
        let declared = match &package.capabilities {
            Some(value) => Some(
                Capabilities::from_json_lenient(value)
                    .map(|(caps, _)| caps)
                    .map_err(|err| format!("{}: {err}", path.display()))?,
            ),
            None => None,
        };
        return Ok(Program {
            code: package.source,
            declared,
        });
    }
    let bundle = flow_bundler::bundle(&flow_bundler::BundleOptions {
        entry: path,
        minify: false,
        split: false,
        ..Default::default()
    })
    .map_err(|err| err.to_string())?;
    Ok(Program {
        code: bundle.code,
        declared: bundle.capabilities,
    })
}
