//! Declarations of `@intacht/flow/updater`'s `useUpdater()` hook.
//!
//! The hook itself is the runtime module (`flow-kernel`'s updater). This
//! module checks the TypeScript those declarations generate, which is what
//! `@intacht/flow/updater` shows an app.

#[cfg(test)]
mod tests {
    fn updater_declarations() -> String {
        let registry = flow_kernel::runtime::registries()
            .iter()
            .find(|registry| registry.specifier() == Some("@intacht/flow/updater"))
            .expect("updater module");
        flow_kernel::element::declarations(registry, &[])
    }

    fn desktop_declarations() -> String {
        let registry = flow_kernel::runtime::registries()
            .iter()
            .find(|registry| registry.specifier() == Some("@intacht/flow/desktop"))
            .expect("desktop module");
        flow_kernel::element::declarations(registry, &[])
    }

    fn setup_declarations() -> String {
        let registry = flow_kernel::runtime::registries()
            .iter()
            .find(|registry| registry.specifier() == Some("@intacht/flow/setup"))
            .expect("setup module");
        flow_kernel::element::declarations(registry, &[])
    }

    #[test]
    fn setup_module_is_declared() {
        let text = setup_declarations();
        for name in ["Setup", "info", "run", "launch", "close"] {
            assert!(text.contains(name), "{name} missing from {text}");
        }
    }

    #[test]
    fn use_updater_is_declared_with_its_fields_and_actions() {
        let text = updater_declarations();
        for name in [
            "useUpdater",
            "checkForUpdates",
            "downloadAndApply",
            "applyOnQuit",
            "openStoreUpdate",
            "rollbackNow",
            "status",
            "tier",
            "progress",
            "verification",
            "trial",
        ] {
            assert!(text.contains(name), "{name} missing from {text}");
        }
    }

    #[test]
    fn desktop_lifecycle_is_declared() {
        let text = desktop_declarations();
        for name in [
            "moveToApplications",
            "installCliSymlink",
            "setLoginItem",
            "moveToTrash",
            "integrateDesktop",
            "uninstallDesktop",
        ] {
            assert!(text.contains(name), "{name} missing from {text}");
        }
    }
}
