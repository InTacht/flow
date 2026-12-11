//! Portable app data directory isolation.
/// The directory of app `id` in a data directory: the id, or `default` for
/// an app without one, or one that is no directory name.
pub fn app_dir_name(id: Option<&str>) -> &str {
    id.filter(|id| is_app_dir_name(id)).unwrap_or("default")
}

/// Whether `seg` is a Windows reserved device name or has a trailing dot/space.
pub(crate) fn is_windows_reserved_segment(seg: &str) -> bool {
    if seg.ends_with(['.', ' ']) {
        return true;
    }
    let stem = seg.split('.').next().unwrap_or(seg);
    let lower = stem.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "con"
            | "prn"
            | "aux"
            | "nul"
            | "com1"
            | "com2"
            | "com3"
            | "com4"
            | "com5"
            | "com6"
            | "com7"
            | "com8"
            | "com9"
            | "com\u{00b9}"
            | "com\u{00b2}"
            | "com\u{00b3}"
            | "lpt1"
            | "lpt2"
            | "lpt3"
            | "lpt4"
            | "lpt5"
            | "lpt6"
            | "lpt7"
            | "lpt8"
            | "lpt9"
            | "lpt\u{00b9}"
            | "lpt\u{00b2}"
            | "lpt\u{00b3}"
    )
}

/// Whether app id `id` names a directory of its own: not empty, no path
/// separator, no `:`, not `.` or `..`, and no Windows reserved device name,
/// so an app's storage stays in the directory its id names.
fn is_app_dir_name(id: &str) -> bool {
    !id.is_empty()
        && !id.contains(['/', '\\', ':', '\0'])
        && id != "."
        && id != ".."
        && !is_windows_reserved_segment(id)
}
