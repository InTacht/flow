//! Real npm-package imports must keep standard modules external to app bundles.

use std::{
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

use crate::{BundleOptions, bundle};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let home = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .expect("home directory for test cache");
        let directory = PathBuf::from(home)
            .join(".cache/flow-test-tmp")
            .join(format!(
                "standard-bundler-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
        std::fs::create_dir_all(&directory).unwrap();
        Self(directory)
    }
    fn write(&self, name: &str, text: &str) {
        let file = self.0.join(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }
    fn build(&self) -> Result<crate::Bundle, crate::BundleError> {
        bundle(&BundleOptions {
            entry: self.0.join("App.ts"),
            minify: false,
            split: false,
            ui_sets: vec![],
            ..Default::default()
        })
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn npm_package_esm_imports_native_standard_modules_without_polyfill_bundles() {
    let fixture = Fixture::new();
    fixture.write(
        "App.ts",
        "import { sample } from 'standard-consumer'; console.log(sample('你好'));\n",
    );
    fixture.write(
        "node_modules/standard-consumer/package.json",
        r#"{"name":"standard-consumer","type":"module","exports":"./index.js"}"#,
    );
    fixture.write("node_modules/standard-consumer/index.js", "import {Buffer} from 'buffer'; import path from 'path'; export const sample = value => path.join('native-standard-marker',Buffer.from(value).toString('hex'));\n");
    let bundled = fixture
        .build()
        .expect("bundle npm dependency importing native standards");
    assert!(
        bundled.code.contains("native-standard-marker"),
        "npm implementation must be bundled: {}",
        bundled.code
    );
    assert!(
        bundled.code.contains("from \"buffer\""),
        "Buffer must remain a native import: {}",
        bundled.code
    );
    assert!(
        bundled.code.contains("from \"path\""),
        "path must remain a native import: {}",
        bundled.code
    );
    assert!(
        !bundled.code.contains("class Buffer"),
        "no Buffer polyfill in an app bundle"
    );
}

#[test]
fn unsupported_node_and_private_type_modules_do_not_silently_bundle() {
    for name in [
        "node:vm",
        "node:buffer",
        "node:fs/promises",
        "events",
        "assert",
        "util",
        "string_decoder",
        "fs",
        "@intacht/flow-llrt-types/buffer",
        "node:crypto/private",
    ] {
        let fixture = Fixture::new();
        fixture.write(
            "App.ts",
            &format!("import * as module from '{name}'; console.log(module);\n"),
        );
        assert!(
            fixture.build().is_err(),
            "{name} must not masquerade as a supported builtin"
        );
    }
}

/// An app is written in TypeScript: a JavaScript module the build resolves
/// inside the app's directory (outside `node_modules/`, `.flow/`) fails,
/// naming the file; the same module from a package is allowed.
#[test]
fn an_apps_own_javascript_module_fails_the_build_naming_the_file() {
    let fixture = Fixture::new();
    fixture.write(
        "App.ts",
        "import { helper } from './helper'; console.log(helper);\n",
    );
    fixture.write("helper.js", "export const helper = 1;\n");
    let message = fixture
        .build()
        .expect_err("an app-local .js module must fail")
        .to_string();
    assert!(message.contains("helper.js"), "{message}");
    assert!(message.contains("TypeScript"), "{message}");
}

#[test]
fn javascript_from_a_node_modules_package_is_allowed() {
    let fixture = Fixture::new();
    fixture.write(
        "App.ts",
        "import { helper } from 'helper-pkg'; console.log(helper);\n",
    );
    fixture.write(
        "node_modules/helper-pkg/package.json",
        r#"{"name":"helper-pkg","type":"module","exports":"./index.js"}"#,
    );
    fixture.write(
        "node_modules/helper-pkg/index.js",
        "export const helper = 1;\n",
    );
    fixture.build().expect("a package's JavaScript is allowed");
}

/// A module named as flow's that flow does not have (the primitives' former
/// homes among them: they are `flow`'s) fails to bundle, naming the ones
/// there are.
#[test]
fn modules_flow_does_not_have_do_not_bundle() {
    for name in [
        "@intacht/flow/list",
        "@intacht/flow/image",
        "@intacht/flow/canvas",
        "@intacht/flow/webview",
        "@intacht/flow/video",
        "@intacht/flow/device",
    ] {
        let fixture = Fixture::new();
        fixture.write(
            "App.ts",
            &format!("import * as module from '{name}'; console.log(module);\n"),
        );
        let message = fixture.build().expect_err(name).to_string();
        assert!(
            message.contains(&format!("flow has no module `{name}`")),
            "{message}"
        );
        assert!(
            message.contains("`@intacht/flow`, `@intacht/flow/desktop`, `@intacht/flow/i18n`, `@intacht/flow/mobile`"),
            "{message}"
        );
    }
}
