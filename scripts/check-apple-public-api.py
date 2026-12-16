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

# Symbols the Apple ObjC runtime and Rust's ObjC glue emit in every
# binary. They are not private framework SPI.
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
}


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


def is_private_symbol(token: str, allow: set[str]) -> bool:
    if token in allow or token.startswith("_Z") or token.startswith("_R"):
        return False
    if token in {"CAFilter", "_CAFilter"} or token.startswith("CAFilter"):
        return True
    for prefix in ("_NS", "_UI"):
        rest = token[len(prefix) :] if token.startswith(prefix) else ""
        if rest[:1].isupper():
            return True
        head = token.split(":", 1)[0]
        rest = head[len(prefix) :] if head.startswith(prefix) else ""
        if rest[:1].isupper() or (head.startswith(prefix) and rest[:1].islower()):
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


def violations_in(text: str, allow: set[str]) -> list[str]:
    seen: set[str] = set()
    out: list[str] = []
    for token in tokens_of(text):
        if token in seen or not is_private_symbol(token, allow):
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
    chunks = [
        tool_text(["otool", "-oV", str(path)]),
        tool_text(["nm", "-m", str(path)]),
        tool_text(["nm", str(path)]),
        tool_text(["strings", "-a", str(path)]),
    ]
    text = "\n".join(chunks)
    if "Mach-O" not in text and "objc" not in text.lower() and not path.exists():
        raise SystemExit(f"could not read Mach-O metadata from {path}")
    return violations_in(text, allow)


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
