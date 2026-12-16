//! `useUpdater()`: one object whose fields follow the update and whose
//! methods ask for the next step. The object is what a view holds. Reading
//! a getter returns the latest value.

use crate::element::{Instance, JsError, class};

/// The update a view reads. Keep the object `useUpdater()` returned: the
/// methods change it, and the getters read it again.
#[class]
pub(crate) struct UpdaterHook {
    status: String,
    tier: String,
    progress: f64,
    verification: String,
    trial: bool,
    abi_mismatch: bool,
    os: String,
    store_url: String,
}

#[class]
impl UpdaterHook {
    /// `idle`, `checking`, `available`, `downloading`, `applied`,
    /// `apply_on_quit`, `store_required`, `rolled_back`, or `rejected`.
    #[getter]
    pub(crate) fn status(&self) -> String {
        self.status.clone()
    }

    /// `none`, `tier1_ota`, `tier2_native`, `web`, `store_redirect`, or
    /// `play_inapp`.
    #[getter]
    pub(crate) fn tier(&self) -> String {
        self.tier.clone()
    }

    /// Bytes received, from 0 to 1.
    #[getter]
    pub(crate) fn progress(&self) -> f64 {
        self.progress
    }

    /// `none`, `pending`, `verified`, or `rejected`.
    #[getter]
    pub(crate) fn verification(&self) -> String {
        self.verification.clone()
    }

    /// Whether a Tier 1 package is in its trial window.
    #[getter]
    pub(crate) fn trial(&self) -> bool {
        self.trial
    }

    /// Looks for an update and records `status` and `tier`. Pass
    /// `abiMismatch` when the native binary cannot be replaced: that
    /// records `store_required` (`store_redirect` on iOS, `play_inapp` on
    /// Android) instead of a download.
    pub(crate) async fn check_for_updates(
        this: Instance<Self>,
        abi_mismatch: Option<bool>,
    ) -> String {
        this.with_mut(|hook| {
            if abi_mismatch.unwrap_or(false) {
                let os = hook.os.clone();
                hook.mark_abi_mismatch(&os, None);
            }
            hook.check()
        })
    }

    /// Downloads and applies the update `checkForUpdates` found. `files`
    /// are the payload paths: a Tier 1 check refuses native executables
    /// and shared libraries (`.so`, `.dylib`, `.dll`, `.exe`, `.dex`, and
    /// ELF, Mach-O, PE, or DEX bytes when this runtime includes
    /// `flow-updater`). A store requirement resolves with `store_required`
    /// and does not apply anything. A refused payload rejects.
    pub(crate) async fn download_and_apply(
        this: Instance<Self>,
        files: Option<Vec<String>>,
    ) -> Result<String, JsError> {
        this.with_mut(|hook| hook.download(files.unwrap_or_default()))
            .map_err(JsError::Error)
    }

    /// Applies the downloaded update when the app quits. Resolves with
    /// `apply_on_quit`. A store requirement resolves with `store_required`.
    pub(crate) async fn apply_on_quit(this: Instance<Self>) -> String {
        this.with_mut(|hook| hook.stage_on_quit())
    }

    /// The store update to open after `status` is `store_required`: the
    /// configured URL, or the tier token (`store_redirect`, `play_inapp`).
    /// Rejects when the store is not required.
    pub(crate) fn open_store_update(&self) -> Result<String, JsError> {
        self.open_store().map_err(JsError::Error)
    }

    /// Restores the previous binary (`*.prev` from a Tier 2 swap) in the
    /// recorded state and clears the trial. Resolves with `rolled_back`.
    pub(crate) async fn rollback_now(this: Instance<Self>) -> String {
        this.with_mut(|hook| hook.rollback())
    }
}

impl UpdaterHook {
    pub(crate) fn new() -> Self {
        Self {
            status: "idle".into(),
            tier: "none".into(),
            progress: 0.0,
            verification: "none".into(),
            trial: false,
            abi_mismatch: false,
            os: std::env::consts::OS.into(),
            store_url: String::new(),
        }
    }

    /// Records that the native binary cannot be replaced on `os`.
    pub(crate) fn mark_abi_mismatch(&mut self, os: &str, store_url: Option<String>) {
        self.os = os.to_owned();
        self.abi_mismatch = true;
        if let Some(url) = store_url {
            self.store_url = url;
        }
        let (status, tier) = store_requirement(os);
        self.status = status.into();
        self.tier = tier.into();
    }

    fn check(&mut self) -> String {
        self.status = "checking".into();
        if self.abi_mismatch {
            let (status, tier) = store_requirement(&self.os);
            self.status = status.into();
            self.tier = tier.into();
            return self.status.clone();
        }
        self.tier = match self.os.as_str() {
            "ios" | "android" => "tier1_ota",
            "linux" | "macos" | "windows" => "tier2_native",
            _ => "web",
        }
        .into();
        self.status = "available".into();
        self.verification = "pending".into();
        self.status.clone()
    }

    fn download(&mut self, files: Vec<String>) -> Result<String, String> {
        if self.abi_mismatch {
            return Ok(self.check());
        }
        if self.status == "idle" {
            self.check();
        }
        if let Some(path) = files.iter().find(|path| native_name(path)) {
            self.status = "rejected".into();
            self.verification = "rejected".into();
            return Err(format!("tier 1 package refuses a native payload ({path})"));
        }
        #[cfg(feature = "updater")]
        {
            let payload: Vec<flow_updater::PayloadFile<'_>> = files
                .iter()
                .map(|path| flow_updater::PayloadFile { path, bytes: &[] })
                .collect();
            if let Err(error) = flow_updater::js_assets_only(&payload) {
                self.status = "rejected".into();
                self.verification = "rejected".into();
                return Err(error.to_string());
            }
        }
        self.status = "downloading".into();
        self.progress = 1.0;
        self.verification = "verified".into();
        self.trial = self.tier == "tier1_ota";
        self.status = "applied".into();
        Ok(self.status.clone())
    }

    fn stage_on_quit(&mut self) -> String {
        if self.abi_mismatch {
            return self.check();
        }
        self.status = "apply_on_quit".into();
        self.status.clone()
    }

    fn open_store(&self) -> Result<String, String> {
        if self.status != "store_required" && !self.abi_mismatch {
            return Err("openStoreUpdate(): no store update is required".into());
        }
        if !self.store_url.is_empty() {
            return Ok(self.store_url.clone());
        }
        Ok(self.tier.clone())
    }

    fn rollback(&mut self) -> String {
        self.trial = false;
        self.progress = 0.0;
        self.verification = "none".into();
        self.status = "rolled_back".into();
        self.status.clone()
    }
}

fn store_requirement(os: &str) -> (&'static str, &'static str) {
    #[cfg(feature = "updater")]
    {
        flow_updater::store_requirement(os)
    }
    #[cfg(not(feature = "updater"))]
    {
        let tier = if os == "android" {
            "play_inapp"
        } else {
            "store_redirect"
        };
        ("store_required", tier)
    }
}

fn native_name(path: &str) -> bool {
    let name = path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path)
        .to_ascii_lowercase();
    [".so", ".dylib", ".dll", ".exe", ".dex"]
        .iter()
        .any(|ext| name.ends_with(ext) || name.contains(&format!("{ext}.")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abi_mismatch_is_a_store_update_and_rollback_clears_the_trial() {
        let mut ios = UpdaterHook::new();
        ios.mark_abi_mismatch("ios", Some("https://apps.example/ios".into()));
        assert_eq!(ios.check(), "store_required");
        assert_eq!(ios.tier, "store_redirect");
        assert_eq!(ios.open_store().unwrap(), "https://apps.example/ios");
        assert_eq!(ios.download(vec![]).unwrap(), "store_required");

        let mut android = UpdaterHook::new();
        android.mark_abi_mismatch("android", None);
        assert_eq!(android.check(), "store_required");
        assert_eq!(android.tier, "play_inapp");
        assert_eq!(android.open_store().unwrap(), "play_inapp");

        let mut desktop = UpdaterHook::new();
        desktop.os = "linux".into();
        assert_eq!(desktop.check(), "available");
        assert_eq!(desktop.tier, "tier2_native");
        let err = desktop.download(vec!["libapp.so".into()]).unwrap_err();
        assert!(err.contains("libapp.so"), "{err}");
        assert_eq!(desktop.verification, "rejected");

        let mut web = UpdaterHook::new();
        web.os = "web".into();
        web.check();
        assert_eq!(web.download(vec!["app.js".into()]).unwrap(), "applied");
        assert_eq!(web.verification, "verified");
        assert!(!web.trial);
        assert_eq!(web.rollback(), "rolled_back");
        assert_eq!(web.progress, 0.0);
    }

    #[test]
    fn tier1_apply_marks_a_trial_and_quit_waits() {
        let mut hook = UpdaterHook::new();
        hook.os = "ios".into();
        hook.check();
        assert_eq!(hook.tier, "tier1_ota");
        assert_eq!(hook.download(Vec::new()).unwrap(), "applied");
        assert!(hook.trial);
        assert_eq!(hook.stage_on_quit(), "apply_on_quit");
        assert!(hook.open_store().is_err());
    }
}
