#!/usr/bin/env bash
set -euo pipefail

repo_root="$(git rev-parse --show-toplevel)"
cd "$repo_root"

python3 - <<'PY'
import glob
import re
import sys

DIAGNOSTIC_STATUS_TYPES = ("RefreshStatus", "SingBoxUpdateStatus", "SourceStatus")
PATTERN = re.compile(r"assert_eq!\s*\(([^;]*?)\)\s*;", re.S)
FIELD_RE = re.compile(r"\.(?:status|ipv6_status)\b(?!\s*\()")


def split_top_level_args(body: str) -> list[str]:
    args: list[str] = []
    cur: list[str] = []
    depth = 0
    in_str = False
    esc = False
    for ch in body:
        if in_str:
            cur.append(ch)
            if esc:
                esc = False
            elif ch == "\\":
                esc = True
            elif ch == '"':
                in_str = False
        else:
            if ch == '"':
                in_str = True
                cur.append(ch)
            elif ch in "([{":
                depth += 1
                cur.append(ch)
            elif ch in ")]}":
                depth -= 1
                cur.append(ch)
            elif ch == "," and depth == 0:
                args.append("".join(cur).strip())
                cur = []
            else:
                cur.append(ch)
    tail = "".join(cur).strip()
    if tail:
        args.append(tail)
    return args


violations: list[str] = []
for pattern in ("src/**/*.rs", "tests/**/*.rs"):
    for path in sorted(glob.glob(pattern, recursive=True)):
        with open(path, encoding="utf-8") as fh:
            text = fh.read()
        for match in PATTERN.finditer(text):
            body = match.group(1)
            if not FIELD_RE.search(body):
                continue
            args = split_top_level_args(body)
            if len(args) == 2 and any(t in args[1] for t in DIAGNOSTIC_STATUS_TYPES):
                line = text.count("\n", 0, match.start()) + 1
                violations.append(
                    f"{path}:{line}: assert_eq!({args[0]}, {args[1]}) missing diagnostic format arg (e.g. \"{{res:?}}\")"
                )

if violations:
    print(
        "ERROR: Diagnostic status assertions must print the full response on failure:",
        file=sys.stderr,
    )
    for item in violations:
        print(f"  {item}", file=sys.stderr)
    sys.exit(1)
PY
