//! Signed packages (`FlowTrust.java`, `FlowView.runPackage`): JS apps only.

use std::sync::Mutex;

use flow_engine::Bundle;
use jni::{
    JNIEnv,
    objects::{JClass, JObjectArray, JString, JValue},
    sys::{jboolean, jlong},
};

use crate::host::host;

/// A trust store and where packages' assets are extracted
/// (`FlowTrust.java`); Java may use it from any thread.
struct Trust {
    store: Mutex<flow_engine::package::TrustStore>,
    packages: std::path::PathBuf,
}

/// A trust store kept in `dir`; 0 (logged) if its state cannot be read.
#[unsafe(no_mangle)]
extern "system" fn Java_dev_flow_Native_trustCreate(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    dir: JString<'_>,
) -> jlong {
    let Ok(dir) = env.get_string(&dir).map(String::from) else {
        return 0;
    };
    let dir = std::path::PathBuf::from(dir);
    match flow_engine::package::TrustStore::open(&dir) {
        Ok(store) => Box::into_raw(Box::new(Trust {
            store: Mutex::new(store),
            packages: dir.join("packages"),
        })) as jlong,
        Err(err) => {
            log::error!("cannot open the trust store in {}: {err}", dir.display());
            0
        }
    }
}

/// # Safety
///
/// `trust` must be a live handle from `trustCreate`.
unsafe fn trust<'a>(trust: jlong) -> &'a Trust {
    // SAFETY: guaranteed by the caller.
    unsafe { &*(trust as *const Trust) }
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_flow_Native_trustAddRoot(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    handle: jlong,
    key: JString<'_>,
) -> jboolean {
    // SAFETY: Java passes its live handle.
    let trust = unsafe { trust(handle) };
    let Ok(key) = env.get_string(&key).map(String::from) else {
        return 0;
    };
    match flow_engine::package::PublicKey::from_base64(&key) {
        Ok(key) => {
            trust.store.lock().expect("trust").add_root(key);
            1
        }
        Err(err) => {
            log::error!("invalid root key: {err}");
            0
        }
    }
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_flow_Native_trustUpdateRevocations(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    handle: jlong,
    json: JString<'_>,
) -> jboolean {
    // SAFETY: Java passes its live handle.
    let trust = unsafe { trust(handle) };
    let Ok(json) = env.get_string(&json).map(String::from) else {
        return 0;
    };
    let result = flow_engine::package::Revocations::from_json(&json)
        .and_then(|list| trust.store.lock().expect("trust").update_revocations(list));
    match result {
        Ok(_) => 1,
        Err(err) => {
            log::error!("revocation list refused: {err}");
            0
        }
    }
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_flow_Native_trustDestroy(_: JNIEnv<'_>, _: JClass<'_>, handle: jlong) {
    if handle != 0 {
        // SAFETY: Java passes its handle once, and never uses it again.
        drop(unsafe { Box::from_raw(handle as *mut Trust) });
    }
}

/// A verified package waiting to run (`FlowPackage.java`).
struct Package {
    bundle: Bundle,
    assets: std::path::PathBuf,
    /// What accepting it records (`trustAcceptPackage`).
    receipt: flow_engine::package::PackageReceipt,
}

/// Verifies and unpacks the package at `path`: the package and its info
/// fields (`FlowPackage`'s), or the refusal. `accept` records the build
/// (older builds of the app are refused from now on); verify-only leaves
/// the accepted builds where they were, so the host runs the package and
/// accepts it (`trustAcceptPackage`) once it proved healthy.
fn open_package(
    trust: &Trust,
    path: String,
    accept: bool,
) -> Result<(Package, Vec<String>), String> {
    let bytes = std::fs::read(&path).map_err(|err| format!("cannot read package {path}: {err}"))?;
    let mut store = trust.store.lock().expect("trust");
    let loaded = if accept {
        flow_engine::load_package(&mut store, &bytes, &trust.packages)
    } else {
        flow_engine::verify_package(&store, &bytes, &trust.packages)
    }
    .map_err(|err| format!("refused package: {err}"))?;
    let fields = {
        let app = &loaded.app;
        vec![
            app.id.clone(),
            app.name.clone(),
            app.version.clone(),
            app.build.to_string(),
            loaded.receipt.sha256.clone(),
            loaded.receipt.key_id.clone(),
            loaded.min_runtime.clone(),
            loaded.signed_at.to_string(),
            if loaded.has_bytecode { "1" } else { "0" }.to_owned(),
        ]
    };
    Ok((
        Package {
            bundle: loaded.bundle,
            assets: loaded.assets,
            receipt: loaded.receipt,
        },
        fields,
    ))
}

/// `trustOpenPackage` (accepts) and `trustVerifyPackage` (does not): a
/// package handle and `info` filled with the app's id, name, version,
/// build, package SHA-256, signing key id, minimum runtime, signing time
/// and bytecode match, or 0 with the reason in `info[0]`.
fn trust_open_package(
    mut env: JNIEnv<'_>,
    trust_handle: jlong,
    path: JString<'_>,
    info: JObjectArray<'_>,
    accept: bool,
) -> jlong {
    // SAFETY: Java passes its live handle.
    let trust = unsafe { trust(trust_handle) };
    let opened = env
        .get_string(&path)
        .map(String::from)
        .map_err(|e| e.to_string())
        .and_then(|path| open_package(trust, path, accept));
    let (handle, fields) = match opened {
        Ok((package, fields)) => (Box::into_raw(Box::new(package)) as jlong, fields),
        Err(message) => (0, vec![message]),
    };
    for (i, field) in fields.into_iter().enumerate() {
        if let Ok(s) = env.new_string(field) {
            let _ = env.set_object_array_element(&info, i as i32, s);
        }
    }
    handle
}

/// Verifies, unpacks and accepts the package at `path` (any thread).
#[unsafe(no_mangle)]
extern "system" fn Java_dev_flow_Native_trustOpenPackage(
    env: JNIEnv<'_>,
    _: JClass<'_>,
    trust_handle: jlong,
    path: JString<'_>,
    info: JObjectArray<'_>,
) -> jlong {
    trust_open_package(env, trust_handle, path, info, true)
}

/// Verifies and unpacks the package at `path` (any thread) without
/// accepting it: the builds accepted before keep verifying.
#[unsafe(no_mangle)]
extern "system" fn Java_dev_flow_Native_trustVerifyPackage(
    env: JNIEnv<'_>,
    _: JClass<'_>,
    trust_handle: jlong,
    path: JString<'_>,
    info: JObjectArray<'_>,
) -> jlong {
    trust_open_package(env, trust_handle, path, info, false)
}

/// Accepts a verified package (older builds of its app are refused from now
/// on; the package is not consumed): false with the reason in `error[0]`
/// when the package or its release key was revoked since it was verified.
#[unsafe(no_mangle)]
extern "system" fn Java_dev_flow_Native_trustAcceptPackage(
    env: JNIEnv<'_>,
    _: JClass<'_>,
    trust_handle: jlong,
    package: jlong,
    error: JObjectArray<'_>,
) -> jboolean {
    if package == 0 {
        return 0;
    }
    // SAFETY: Java passes its live handles.
    let (trust, package) = unsafe { (trust(trust_handle), &*(package as *const Package)) };
    let result = trust
        .store
        .lock()
        .expect("trust")
        .accept_receipt(&package.receipt);
    match result {
        Ok(()) => 1,
        Err(err) => {
            let message = err.to_string();
            if let Ok(s) = env.new_string(&message) {
                let _ = env.set_object_array_element(&error, 0, s);
            }
            log::error!("cannot accept the package: {message}");
            0
        }
    }
}

/// The highest build of `app_id` accepted so far (older ones are refused),
/// or -1 when none was.
#[unsafe(no_mangle)]
extern "system" fn Java_dev_flow_Native_trustAcceptedBuild(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    trust_handle: jlong,
    app_id: JString<'_>,
) -> jlong {
    // SAFETY: Java passes its live handle.
    let trust = unsafe { trust(trust_handle) };
    let Ok(app_id) = env.get_string(&app_id).map(String::from) else {
        return -1;
    };
    trust
        .store
        .lock()
        .expect("trust")
        .accepted_build(&app_id)
        .map(|build| build as jlong)
        .unwrap_or(-1)
}

/// Runs a package from `trustOpenPackage` (taking it).
#[unsafe(no_mangle)]
extern "system" fn Java_dev_flow_Native_runPackage(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    handle: jlong,
    package: jlong,
) {
    // SAFETY: Java passes its live handle and a package it never uses again.
    let (host, package) = unsafe { (host(handle), Box::from_raw(package as *mut Package)) };
    // Before the engine starts: it may read assets (fonts) at once.
    let set = env
        .new_string(package.assets.to_string_lossy())
        .and_then(|dir| {
            env.call_method(
                host.view.as_obj(),
                "usePackageAssets",
                "(Ljava/lang/String;)V",
                &[JValue::Object(&dir)],
            )
        });
    if let Err(err) = set {
        return log::error!("cannot set the package's assets: {err}");
    }
    host.load(package.bundle);
}

/// The package a packaged app (`AppActivity`) runs instead of `shipped`,
/// the bundle in its APK: a newer signed package of its code it downloaded,
/// verified against the roots `updater` (its `flow-updater.json`) trusts
/// (`flow_engine::updates`); the view then reads the package's assets.
/// `None`: the shipped bundle runs (it reads `updater` either way).
pub(crate) fn downloaded(
    env: &mut JNIEnv<'_>,
    host: &crate::host::Host,
    shipped: &mut Bundle,
    updater: &JString<'_>,
) -> Option<Bundle> {
    let updater = String::from(env.get_string(updater).ok()?);
    let run = flow_engine::updates::package_to_run(
        shipped,
        Some(updater.into_bytes()),
        host.support_dir.as_deref(),
    )?;
    // Before the engine starts: it may read assets (fonts) at once.
    let set = env
        .new_string(run.assets.to_string_lossy())
        .and_then(|dir| {
            env.call_method(
                host.view.as_obj(),
                "usePackageAssets",
                "(Ljava/lang/String;)V",
                &[JValue::Object(&dir)],
            )
        });
    match set {
        Ok(_) => Some(run.bundle),
        Err(err) => {
            log::error!("cannot set the package's assets, running the app's own: {err}");
            None
        }
    }
}

/// Frees a package that will not run.
#[unsafe(no_mangle)]
extern "system" fn Java_dev_flow_Native_packageFree(_: JNIEnv<'_>, _: JClass<'_>, package: jlong) {
    if package != 0 {
        // SAFETY: Java passes a package it never uses again.
        drop(unsafe { Box::from_raw(package as *mut Package) });
    }
}
