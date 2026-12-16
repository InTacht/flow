//! Tier 1 store policy: a package update may carry JS, bytecode, and assets.
//! A native executable or shared library is a store update, not an OTA package.

use crate::Error;

/// One file of a package payload. `bytes` may be a prefix; magic checks use
/// only the leading bytes.
pub struct PayloadFile<'a> {
    /// Path inside the package, slash or backslash separated.
    pub path: &'a str,
    /// File contents, or a prefix long enough for a magic number.
    pub bytes: &'a [u8],
}

const NATIVE_EXT: &[&str] = &[".so", ".dylib", ".dll", ".exe", ".dex"];

/// Mach-O thin, fat, and byte-swapped magics, plus the 64-bit fat magic.
const MACHO: [u32; 8] = [
    0xFEED_FACE,
    0xFEED_FACF,
    0xCEFA_EDFE,
    0xCFFA_EDFE,
    0xCAFE_BABE,
    0xCAFE_BABF,
    0xBEBA_FECA,
    0xBFBA_FECA,
];

/// Refuses a Tier 1 `.fpkg` payload that contains a native executable or
/// shared library. The check is the file name (`.so`, `.dylib`, `.dll`,
/// `.exe`, `.dex`, including a versioned `.so.1`) and the leading magic
/// (ELF, Mach-O, PE, DEX). JS, bytecode, JSON, and ordinary assets pass.
pub fn js_assets_only(files: &[PayloadFile<'_>]) -> Result<(), Error> {
    for file in files {
        if native_name(file.path) || native_magic(file.bytes) {
            return Err(Error::Download(format!(
                "tier 1 package refuses a native payload ({})",
                file.path
            )));
        }
    }
    Ok(())
}

/// `status` and `tier` when the native ABI changed and the store must
/// deliver the binary. iOS is `store_redirect`. Android is `play_inapp`.
pub fn store_requirement(os: &str) -> (&'static str, &'static str) {
    let tier = if os == "android" {
        "play_inapp"
    } else {
        "store_redirect"
    };
    ("store_required", tier)
}

fn native_name(path: &str) -> bool {
    let name = path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path)
        .to_ascii_lowercase();
    NATIVE_EXT
        .iter()
        .any(|ext| name.ends_with(ext) || name.contains(&format!("{ext}.")))
}

fn native_magic(bytes: &[u8]) -> bool {
    if bytes.starts_with(&[0x7f, b'E', b'L', b'F']) || bytes.starts_with(b"MZ") {
        return true;
    }
    if bytes.starts_with(b"dex\n") {
        return true;
    }
    if bytes.len() < 4 {
        return false;
    }
    let word = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    MACHO.contains(&word)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file<'a>(path: &'a str, bytes: &'a [u8]) -> PayloadFile<'a> {
        PayloadFile { path, bytes }
    }

    #[test]
    fn js_bytecode_and_assets_pass() {
        let files = [
            file("app.js", b"export const n = 1\n"),
            file("bundle.flowc", &[0x01, 0x02, 0x03, 0x04]),
            file("assets/icon.png", b"\x89PNG\r\n\x1a\n"),
            file("notes.json", b"{}"),
        ];
        assert!(js_assets_only(&files).is_ok());
    }

    #[test]
    fn native_names_and_magic_are_refused() {
        let elf = [0x7f, b'E', b'L', b'F', 2, 1, 1, 0];
        let macho = [0xfe, 0xed, 0xfa, 0xcf, 0, 0, 0, 0];
        let pe = b"MZ\x90\x00rest";
        let dex = b"dex\n035\x00";
        let cases = [
            file("libapp.so", b""),
            file("libapp.so.1", b"not elf"),
            file("App.dylib", b""),
            file("helper.exe", b""),
            file("plugin.dll", b""),
            file("classes.dex", b""),
            file("assets/payload.js", &elf),
            file("native.bin", &macho),
            file("setup.bin", pe),
            file("code.dex", dex),
        ];
        for case in cases {
            let err = js_assets_only(std::slice::from_ref(&case)).unwrap_err();
            let message = err.to_string();
            assert!(
                message.contains(case.path),
                "{message} should name {}",
                case.path
            );
        }
    }

    #[test]
    fn abi_mismatch_names_the_store_tier() {
        assert_eq!(
            store_requirement("ios"),
            ("store_required", "store_redirect")
        );
        assert_eq!(
            store_requirement("android"),
            ("store_required", "play_inapp")
        );
        assert_eq!(
            store_requirement("macos"),
            ("store_required", "store_redirect")
        );
    }
}
