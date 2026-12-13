//! Stamps the CLI with its source revision, release channel and (for a
//! nightly) build date without
//! changing crate versions.
use std::{
    env, fs,
    path::{Path, PathBuf},
};

fn is_sha40(value: &str) -> bool {
    value.len() == 40 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

fn resolve_git_dir(root: &Path) -> Option<PathBuf> {
    let dot_git = root.join(".git");
    if dot_git.is_dir() {
        return Some(dot_git);
    }
    if dot_git.is_file() {
        let text = fs::read_to_string(&dot_git).ok()?;
        let rel = text.trim().strip_prefix("gitdir:")?.trim();
        let path = Path::new(rel);
        return Some(if path.is_relative() {
            root.join(path)
        } else {
            path.to_path_buf()
        });
    }
    None
}

fn resolve_common_dir(git_dir: &Path) -> PathBuf {
    let commondir = git_dir.join("commondir");
    if let Ok(text) = fs::read_to_string(&commondir) {
        let rel = text.trim();
        if !rel.is_empty() {
            let path = Path::new(rel);
            return if path.is_relative() {
                git_dir.join(path)
            } else {
                path.to_path_buf()
            };
        }
    }
    git_dir.to_path_buf()
}

fn resolve_git_head(root: &Path) -> Option<String> {
    let git_dir = resolve_git_dir(root)?;
    let common_dir = resolve_common_dir(&git_dir);
    let head_path = git_dir.join("HEAD");
    if head_path.exists() {
        println!("cargo:rerun-if-changed={}", head_path.display());
    }
    let head = fs::read_to_string(&head_path).ok()?;
    let head = head.trim();
    if is_sha40(head) {
        return Some(head.to_owned());
    }
    let ref_name = head.strip_prefix("ref:")?.trim();
    let loose = [git_dir.join(ref_name), common_dir.join(ref_name)]
        .into_iter()
        .find(|p| p.is_file());
    if let Some(loose_path) = loose {
        println!("cargo:rerun-if-changed={}", loose_path.display());
        let sha = fs::read_to_string(&loose_path).ok()?;
        let sha = sha.trim();
        return is_sha40(sha).then(|| sha.to_owned());
    }
    let refs_dir = common_dir.join("refs");
    if refs_dir.exists() {
        println!("cargo:rerun-if-changed={}", refs_dir.display());
    }
    let packed = common_dir.join("packed-refs");
    if packed.exists() {
        println!("cargo:rerun-if-changed={}", packed.display());
        let contents = fs::read_to_string(&packed).ok()?;
        for line in contents.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with('^') {
                continue;
            }
            let mut parts = line.split_whitespace();
            if let (Some(sha), Some(name)) = (parts.next(), parts.next())
                && name == ref_name
                && is_sha40(sha)
            {
                return Some(sha.to_owned());
            }
        }
    }
    None
}

fn short_sha(value: &str) -> Option<String> {
    (value.len() >= 7 && value.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| value[..7].to_owned())
}

/// The UTC date of the build, `YYYY-MM-DD`: the night a nightly was packed.
/// `SOURCE_DATE_EPOCH` pins it for reproducible builds.
fn build_date() -> String {
    println!("cargo:rerun-if-env-changed=SOURCE_DATE_EPOCH");
    let secs = env::var("SOURCE_DATE_EPOCH")
        .ok()
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs() as i64)
        });
    // Days since 1970-01-01 to a civil date (Howard Hinnant's algorithm).
    let z = secs.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Main-thread stack of the `flow` binary. The JS host lets QuickJS use up
/// to 4 MB (`Limits::stack_bytes`), and the CLI evaluates on its main thread.
/// Windows reserves only 1 MB for that thread, so QuickJS overflowed the real
/// stack before its own limit tripped. Match the engine thread size.
const MAIN_STACK_BYTES: u64 = 8 << 20;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        match env::var("CARGO_CFG_TARGET_ENV").as_deref() {
            Ok("msvc") => println!("cargo:rustc-link-arg-bins=/STACK:{MAIN_STACK_BYTES}"),
            _ => println!("cargo:rustc-link-arg-bins=-Wl,--stack,{MAIN_STACK_BYTES}"),
        }
    }
    let manifest =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("Cargo manifest directory"));
    let root = manifest.parent().and_then(Path::parent);
    // A published crate can live inside someone else's Git repository.
    let checkout = root.is_some_and(|root| {
        root.join(".git").exists() && root.join("crates/flow-command") == manifest
    });
    println!("cargo:rerun-if-env-changed=GITHUB_SHA");
    let full = if checkout {
        resolve_git_head(root.expect("checked root"))
    } else {
        let vcs = manifest.join(".cargo_vcs_info.json");
        if vcs.exists() {
            println!("cargo:rerun-if-changed={}", vcs.display());
        }
        fs::read(vcs)
            .ok()
            .and_then(|data| serde_json::from_slice::<serde_json::Value>(&data).ok())
            .and_then(|data| data["git"]["sha1"].as_str().map(str::to_owned))
    }
    .filter(|sha| is_sha40(sha))
    .or_else(|| env::var("GITHUB_SHA").ok().filter(|sha| is_sha40(sha)));
    let revision = full
        .as_deref()
        .and_then(short_sha)
        .unwrap_or_else(|| "unknown".to_owned());
    println!("cargo:rustc-env=FLOW_GIT_SHA={revision}");
    // What `Flow::of` compares a Git pin against: a version alone cannot tell
    // two builds of the same version apart.
    println!(
        "cargo:rustc-env=FLOW_GIT_SHA_FULL={}",
        full.as_deref().unwrap_or("unknown")
    );

    // The release channel the build is published on: the nightly workflow
    // sets `nightly`, `flow upgrade` stays on it. Anything else is `stable`.
    println!("cargo:rerun-if-env-changed=FLOW_CHANNEL");
    let nightly = env::var("FLOW_CHANNEL").as_deref() == Ok("nightly");
    println!(
        "cargo:rustc-env=FLOW_CHANNEL={}",
        if nightly { "nightly" } else { "stable" }
    );
    let version = env::var("CARGO_PKG_VERSION").expect("package version");
    let version = if nightly {
        format!("{version} ({revision} nightly {})", build_date())
    } else {
        format!("{version} ({revision})")
    };
    println!("cargo:rustc-env=FLOW_VERSION_TEXT={version}");
}
