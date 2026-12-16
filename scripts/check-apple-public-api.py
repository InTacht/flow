#!/usr/bin/env python3
"""Scan Mach-O binaries for private Objective-C classes and selectors.

Looks at `otool -oV` and `nm` output (Objective-C class and selector
symbols) for `_NS*`, `_UI*` and `CAFilter`. A line-oriented allowlist
drops symbols the ObjC runtime itself emits. `--self-test` checks the
matcher without a binary.
"""

from __future__ import annotations

import argparse
import subprocess
import sys
from pathlib import Path

# Symbols the Apple ObjC runtime, Darwin public CRT/dyld headers
# (`<crt_externs.h>`, `<mach-o/dyld.h>`), and Rust's std/ObjC glue emit in
# every macOS binary. They are public system ABI, not private framework SPI.
DEFAULT_ALLOW = {
    "__NSConcreteStackBlock",
    "__NSConcreteGlobalBlock",
    "__NSConcreteMallocBlock",
    "__NSConcreteAutoBlock",
    "__NSConcreteFinalizingBlock",
    "_NSConcreteStackBlock",
    "_NSConcreteGlobalBlock",
    "_NSConcreteMallocBlock",
    "_NSZoneMalloc",
    "_NSZoneFree",
    "NSConcreteStackBlock",
    "NSConcreteGlobalBlock",
    "NSConcreteMallocBlock",
    "__NSGetArgc",
    "__NSGetArgv",
    "__NSGetEnviron",
    "__NSGetExecutablePath",
    "_NSGetArgc",
    "_NSGetArgv",
    "_NSGetEnviron",
    "_NSGetExecutablePath",
}

OBJC_CLASS_PREFIXES = (
    "_OBJC_CLASS_$_",
    "_OBJC_METACLASS_$_",
    "OBJC_CLASS_$_",
    "OBJC_METACLASS_$_",
)


def load_allowlist(path: Path | None) -> set[str]:
    allow = set(DEFAULT_ALLOW)
    if path is None:
        return allow
    text = path.read_text(encoding="utf-8")
    for line in text.splitlines():
        line = line.split("#", 1)[0].strip()
        if line:
            allow.add(line)
    return allow


def is_private_objc_name(name: str, allow: set[str]) -> bool:
    if name in allow or name.startswith("_Z") or name.startswith("_R"):
        return False
    if name in {"CAFilter", "_CAFilter"} or name.startswith("CAFilter"):
        return True
    head = name.split(":", 1)[0]
    for prefix in ("_NS", "_UI"):
        if head.startswith(prefix):
            rest = head[len(prefix) :]
            if rest[:1].isalpha():
                return True
    return False


def is_private_nm_symbol(token: str, allow: set[str]) -> bool:
    if token in allow or token.startswith("_Z") or token.startswith("_R"):
        return False
    for objc_prefix in OBJC_CLASS_PREFIXES:
        if token.startswith(objc_prefix):
            return is_private_objc_name(token[len(objc_prefix) :], allow)
    # Mach-O prepends a single `_` to all C symbols, so public AppKit/Foundation
    # constants like NSBeep or NSDefaultRunLoopMode appear as `_NSBeep` and
    # `_NSDefaultRunLoopMode` in `nm`. Private C symbols (`_NS*`/`_UI*`) carry
    # two leading underscores (`__NS*`/`__UI*`).
    if token.startswith("__NS") or token.startswith("__UI"):
        return is_private_objc_name(token[1:], allow)
    if token in {"_CAFilter", "CAFilter"}:
        return True
    return False


def tokens_of(text: str) -> list[str]:
    found: list[str] = []
    current: list[str] = []
    for char in text:
        if char.isalnum() or char in "_$:":
            current.append(char)
        else:
            if current:
                found.append("".join(current))
                current = []
    if current:
        found.append("".join(current))
    return found


def violations_in(text: str, allow: set[str], *, nm_mode: bool = False) -> list[str]:
    seen: set[str] = set()
    out: list[str] = []
    check = is_private_nm_symbol if nm_mode else is_private_objc_name
    for token in tokens_of(text):
        if token in seen or not check(token, allow):
            continue
        seen.add(token)
        out.append(token)
    return out


def tool_text(cmd: list[str]) -> str:
    try:
        result = subprocess.run(cmd, check=False, capture_output=True, text=True)
    except FileNotFoundError:
        return ""
    return result.stdout + "\n" + result.stderr


def scan_binary(path: Path, allow: set[str]) -> list[str]:
    if not path.is_file():
        raise SystemExit(f"not a file: {path}")
    objc_text = "\n".join(
        [
            tool_text(["otool", "-oV", str(path)]),
            tool_text(["otool", "-v", "-s", "__TEXT", "__objc_methname", str(path)]),
            tool_text(["otool", "-v", "-s", "__TEXT", "__objc_classname", str(path)]),
        ]
    )
    nm_text = "\n".join(
        [
            tool_text(["nm", "-m", str(path)]),
            tool_text(["nm", str(path)]),
        ]
    )
    found: list[str] = []
    seen: set[str] = set()
    for sym in violations_in(objc_text, allow, nm_mode=False) + violations_in(
        nm_text, allow, nm_mode=True
    ):
        if sym not in seen:
            seen.add(sym)
            found.append(sym)
    return found


def self_test() -> int:
    allow = load_allowlist(None)
    forbidden = violations_in(
        "\n".join(
            [
                "_OBJC_CLASS_$_NSString",
                "_OBJC_CLASS_$_UIView",
                "setFrame:",
                "_NSAutoreleasePool",
                "_UIStatusBar",
                "CAFilter",
                "__NSConcreteStackBlock",
                "_ZN3std4test",
            ]
        ),
        allow,
    )
    expected = {"_NSAutoreleasePool", "_UIStatusBar", "CAFilter"}
    if set(forbidden) != expected:
        print(f"self-test: expected {sorted(expected)}, got {forbidden}", file=sys.stderr)
        return 1
    nm_forbidden = violations_in(
        "\n".join(
            [
                "U _NSBeep",
                "U _NSDefaultRunLoopMode",
                "U _NSWindowDidResizeNotification",
                "U _OBJC_CLASS_$_NSWindow",
                "U _OBJC_CLASS_$__NSPrivateView",
                "U _OBJC_CLASS_$__UIStatusBar",
                "U _OBJC_CLASS_$_CAFilter",
                "U __NSPrivateHelper",
                "U __NSConcreteStackBlock",
                "U __NSGetArgc",
                "U __NSGetArgv",
                "U __NSGetEnviron",
                "U __NSGetExecutablePath",
            ]
        ),
        allow,
        nm_mode=True,
    )
    nm_expected = {
        "_OBJC_CLASS_$__NSPrivateView",
        "_OBJC_CLASS_$__UIStatusBar",
        "_OBJC_CLASS_$_CAFilter",
        "__NSPrivateHelper",
    }
    if set(nm_forbidden) != nm_expected:
        print(
            f"self-test (nm): expected {sorted(nm_expected)}, got {nm_forbidden}",
            file=sys.stderr,
        )
        return 1
    clean = violations_in(
        "_OBJC_CLASS_$_NSString _OBJC_CLASS_$_UIView setFrame: layoutSubviews __NSConcreteStackBlock",
        allow,
    )
    if clean:
        print(f"self-test: public symbols were flagged: {clean}", file=sys.stderr)
        return 1
    allowed = violations_in("_NSZoneMalloc", allow)
    if allowed:
        print(f"self-test: allowlist missed {allowed}", file=sys.stderr)
        return 1
    print("apple public API self-test passed")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binaries", nargs="*", type=Path, help="Mach-O binaries to scan")
    parser.add_argument("--allowlist", type=Path, help="extra allowed symbols, one per line")
    parser.add_argument("--self-test", action="store_true", help="check the matcher and exit")
    args = parser.parse_args()
    if args.self_test:
        if args.binaries:
            print("self-test takes no binaries", file=sys.stderr)
            return 2
        return self_test()
    if not args.binaries:
        parser.error("pass at least one binary, or --self-test")
    allow = load_allowlist(args.allowlist)
    failed = False
    for binary in args.binaries:
        found = scan_binary(binary, allow)
        if found:
            failed = True
            print(f"{binary}: private Apple symbols: {', '.join(found)}", file=sys.stderr)
        else:
            print(f"{binary}: public Apple API")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
