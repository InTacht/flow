//! The web runtime and the website's demos: `flow.wasm` (`flow-platform-web`
//! with feature `browser`, the runtime `flow package --target web` ships as
//! `flow-browser.wasm`) plus its JS runtime and player page, each demo of
//! `website/demos/*.tsx` compiled by `flow build` to an ES module the
//! browser's JavaScript engine runs, and the gallery (`examples/play`)
//! published with `flow package --target web`, the website's showcase.
//!
//! ```text
//! <out>/index.html    the player: runs demos/<name>.js for `#<name>`
//! <out>/flow.js        the DOM runtime, with the browser host it imports:
//! <out>/browser/      the browser host's modules (`web/browser/*.js`)
//! <out>/flow.wasm      the engine and core
//! <out>/flow-playground.wasm   the same plus the TSX compiler (the playground)
//! <out>/demos/<name>.js       a demo as an ES module
//! <out>/gallery/      the gallery as `flow package --target web` writes it:
//! <out>/gallery/flow.<digest>.js     the DOM runtime (minified)
//! <out>/gallery/flow.<digest>.wasm   the engine and core
//! ```
//!
//! `astro dev` serves the player from its sources instead.

use std::{fs, path::Path};

use anyhow::Context as _;

use crate::{
    android,
    dist::{cargo, copy, remove},
    term::{self, run},
};

const WASM: &str = "wasm32-unknown-unknown";

pub(crate) fn build(out: &Path) -> anyhow::Result<()> {
    let root = android::root();
    // Relative to the workspace, wherever `cargo xtask` runs from.
    let out = root.join(out);
    // The playground: the browser runtime plus the TSX compiler, in its own
    // target directory: switching the feature would rebuild the
    // other one every time. A Cargo that ignores `--target-dir` (its
    // builds are kept apart by their features anyway) and puts the file in
    // `target/`, where the embedded runtime below lands too: the file is
    // taken from whichever of the two the build wrote, before that build
    // replaces it.
    let playground = [root.join("target/web-playground"), root.join("target")]
        .map(|dir| dir.join(WASM).join("web/flow_platform_web.wasm"));
    for file in &playground {
        remove(file)?;
    }
    cargo(
        &[
            "build",
            "--profile",
            "web",
            "-p",
            "flow-platform-web",
            "--no-default-features",
            "--features",
            "compiler",
            "--target",
            WASM,
            "--target-dir",
            "target/web-playground",
        ],
        "flow-playground.wasm",
    )?;
    let built = playground
        .iter()
        .find(|file| file.exists())
        .context("the playground's build wrote no flow_platform_web.wasm")?;
    copy(built, &out.join("flow-playground.wasm"))?;
    cargo(&["build", "--release", "-p", "flow-command"], "flow")?;
    fs::create_dir_all(out.join("demos"))?;
    let web = root.join("crates/flow-platform-web/web");
    // The runtime `flow package --target web` ships (`WebKind::Browser`), in
    // the same target directory and profile: packaging the gallery below
    // reuses it.
    cargo(
        &[
            "build",
            "--profile",
            "web",
            "-p",
            "flow-platform-web",
            "--no-default-features",
            "--features",
            "browser",
            "--target",
            WASM,
        ],
        "the embedded web runtime",
    )?;
    let embedded = root.join("target").join(WASM).join("web");
    copy(
        &embedded.join("flow_platform_web.wasm"),
        &embedded.join("flow.wasm"),
    )?;
    copy(&embedded.join("flow.wasm"), &out.join("flow.wasm"))?;
    copy(&web.join("flow.js"), &out.join("flow.js"))?;
    // `flow.js` imports the browser host from `./browser/`; its tests and
    // checks stay in the source tree.
    for entry in fs::read_dir(web.join("browser")).context("web/browser")? {
        let path = entry?.path();
        let name = path.file_name().context("name")?;
        if path.extension().is_some_and(|e| e == "js" || e == "txt") {
            copy(&path, &out.join("browser").join(name))?;
        }
    }

    let flow = root.join(format!(
        "target/release/flow{}",
        std::env::consts::EXE_SUFFIX
    ));
    let demos = root.join("website/demos");
    let tmp = root.join("target/web-demos");
    let step = term::Step::start("bundling the website's demos");
    let mut demos_built = 0;
    for entry in fs::read_dir(&demos).context("website/demos")? {
        let path = entry?.path();
        if path.extension().is_none_or(|e| e != "tsx") {
            continue;
        }
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .context("demo name")?
            .to_owned();
        let dir = tmp.join(&name);
        run(std::process::Command::new(&flow)
            .args(["build", "--release", "-o"])
            .arg(&dir)
            .arg(&path))
        .with_context(|| format!("bundling {name}"))?;
        copy(
            &dir.join("bundle.js"),
            &out.join("demos").join(format!("{name}.js")),
        )?;
        // Bytecode an earlier player ran.
        let _ = fs::remove_file(out.join("demos").join(format!("{name}.flowc")));
        demos_built += 1;
    }
    if demos.join("assets").is_dir() {
        for entry in fs::read_dir(demos.join("assets"))? {
            let path = entry?.path();
            if path.is_file() {
                copy(
                    &path,
                    &out.join("assets").join(path.file_name().context("name")?),
                )?;
            }
        }
    }
    step.done(format!("bundled {demos_built} demos"));

    // The gallery, as apps are published: its own page and content-addressed
    // files, all relative, so it works under any base path of the site.
    let step = term::Step::start("packaging the gallery for the web");
    let packaged = tmp.join("gallery");
    if packaged.exists() {
        fs::remove_dir_all(&packaged)?;
    }
    run(std::process::Command::new(&flow)
        .args(["package", "--target", "web", "-o"])
        .arg(&packaged)
        .arg(root.join("examples/play")))
    .context("packaging the gallery")?;
    let gallery = out.join("gallery");
    if gallery.exists() {
        fs::remove_dir_all(&gallery)?;
    }
    // `<packaged>/<the app's name>/`, the one directory there.
    let site = fs::read_dir(&packaged)?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .find(|p| p.is_dir())
        .context("flow package wrote no site")?;
    fs::rename(&site, &gallery).or_else(|_| copy_dir(&site, &gallery))?;
    step.done("packaged the gallery");

    copy(&web.join("index.html"), &out.join("index.html"))?;
    // The embedded player and playground share the gallery's syntax data
    // and `EmojiPicker`'s emoji.
    for (data, what) in [("syntaxes", "syntax data"), ("emoji", "emoji")] {
        let prefix = format!("flow-{data}.");
        let file = fs::read_dir(&gallery)?
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .find(|path| {
                path.file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with(&prefix))
            })
            .with_context(|| format!("the gallery has no {what}"))?;
        copy(&file, &out.join(format!("flow-{data}.bin")))?;
    }
    term::note(out.strip_prefix(&root).unwrap_or(&out).display());
    Ok(())
}

fn copy_dir(from: &Path, to: &Path) -> anyhow::Result<()> {
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let dest = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &dest)?;
        } else {
            copy(&entry.path(), &dest)?;
        }
    }
    Ok(())
}
