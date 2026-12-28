#!/usr/bin/env python3
"""Measure line-level overlap against the upstream project we take code from.

The repository is a mixed-license work: four files derive from
NekoSportsWorldTool (CC BY-NC 4.0) and the rest is MIT, with a handful of
non-expressive fragments left in the MIT side (protocol field names, a physics
formula, an idiomatic join). THIRD-PARTY.md records those fragments by hand.
A hand-written record drifts, so this script measures it instead.

The upstream project can disappear at any time (the original repo was emptied
and archived on 2026-11-03), which is why this is a pre-release manual check
rather than a CI gate: a missing mirror must not turn the build red.

Usage:
    git clone https://github.com/GAN1112233131/NekoSportsWorldTool /tmp/neko
    python3 tools/license_overlap.py --upstream /tmp/neko

Exit codes: 0 = overlap is within the recorded baseline, 1 = something new or
larger than recorded, 2 = bad invocation.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import sys
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
BASELINE_PATH = Path(__file__).resolve().parent / "license_overlap_baseline.json"

# 判定阈值：连续多少行完全相同才算一处重合。
WINDOW = 5

# 归一化：去首尾空白，丢掉长度 <3 的结构行（`}`、`);`、`};`）。这些行两侧必然相同，
# 留着会把上游每个文件都连成本地每个文件——实测会刷出四百多条假重合。
MIN_LINE_CHARS = 3
# 但光滤短行不够：`#[cfg(test)] / mod tests { / use super::*;` 这类样板能凑满 5 行
# 且每行都够长。所以再要求块内至少有一行是真正的代码（≥15 字符），纯样板才被排除。
MIN_BLOCK_LINE_CHARS = 15
SKIP_DIRS = {"target", "node_modules", ".git", "dist"}


def normalize(path: Path) -> list[str]:
    out: list[str] = []
    with path.open(encoding="utf-8", errors="replace") as handle:
        for line in handle:
            stripped = line.strip()
            if len(stripped) >= MIN_LINE_CHARS:
                out.append(stripped)
    return out


def rust_files(root: Path) -> list[Path]:
    if not root.is_dir():
        return []
    files = []
    for path in root.rglob("*.rs"):
        if SKIP_DIRS & set(path.relative_to(root).parts):
            continue
        files.append(path)
    return sorted(files)


def window_keys(lines: list[str]) -> set[bytes]:
    keys = set()
    for i in range(len(lines) - WINDOW + 1):
        chunk = "\x00".join(lines[i : i + WINDOW]).encode()
        keys.add(hashlib.blake2b(chunk, digest_size=8).digest())
    return keys


def longest_blocks(a: list[str], b: list[str]) -> list[tuple[int, int, int]]:
    """Return non-overlapping maximal common blocks of `(lines, a_start, b_start)`."""
    n, m = len(a), len(b)
    prev = [0] * (m + 1)
    found: list[tuple[int, int]] = []
    for i in range(1, n + 1):
        cur = [0] * (m + 1)
        for j in range(1, m + 1):
            if a[i - 1] == b[j - 1]:
                length = prev[j - 1] + 1
                cur[j] = length
                if length >= WINDOW:
                    found.append((length, i))
        prev = cur
    blocks: list[tuple[int, int, int]] = []
    for length, i in sorted(found, reverse=True):
        start = i - length
        if any(not (start + length <= s or start >= s + kept) for kept, s, _ in blocks):
            continue
        # 纯样板块（测试模块头之类）没有表达性，不算重合。
        if max(len(line) for line in a[start : start + length]) < MIN_BLOCK_LINE_CHARS:
            continue
        blocks.append((length, start, 0))
    return sorted(blocks, key=lambda item: item[1])


def local_files() -> list[Path]:
    files: list[Path] = []
    for sub in ("src", "crates", "tests"):
        files.extend(rust_files(REPO_ROOT / sub))
    if (REPO_ROOT / "build.rs").is_file():
        files.append(REPO_ROOT / "build.rs")
    return sorted(set(files))


def measure(upstream: Path) -> dict[tuple[str, str], int]:
    """Map `(local, upstream)` relative paths to the longest common block."""
    up_files = rust_files(upstream)
    if not up_files:
        print(f"license_overlap: {upstream} 下没有 .rs 文件，路径对吗？", file=sys.stderr)
        raise SystemExit(2)

    index: dict[bytes, set[str]] = {}
    for path in up_files:
        rel = str(path.relative_to(upstream))
        for key in window_keys(normalize(path)):
            index.setdefault(key, set()).add(rel)

    results: dict[tuple[str, str], int] = {}
    for path in local_files():
        rel = str(path.relative_to(REPO_ROOT))
        lines = normalize(path)
        if len(lines) < WINDOW:
            continue
        keys = window_keys(lines)
        candidates: set[str] = set()
        for key in keys:
            candidates |= index.get(key, set())
        for upstream_rel in sorted(candidates):
            other = normalize(upstream / upstream_rel)
            if not other:
                continue
            blocks = longest_blocks(lines, other)
            if blocks:
                results[(rel, upstream_rel)] = max(length for length, _, _ in blocks)
    return results


def load_baseline() -> dict:
    if not BASELINE_PATH.is_file():
        print(f"license_overlap: 缺少基线 {BASELINE_PATH}", file=sys.stderr)
        raise SystemExit(2)
    with BASELINE_PATH.open(encoding="utf-8") as handle:
        return json.load(handle)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--upstream",
        required=True,
        type=Path,
        help="NekoSportsWorldTool 的本地克隆路径",
    )
    args = parser.parse_args()

    baseline = load_baseline()
    allowed: dict[tuple[str, str], int] = {
        (entry["local"], entry["upstream"]): entry["max_lines"]
        for entry in baseline["expected"]
    }

    results = measure(args.upstream)
    if not results:
        print("license_overlap: 没有发现 ≥5 行的连续重合。")
        return 0

    problems: list[str] = []
    print(f"{'行数':>4}  本地文件  ←  上游文件")
    for (local, upstream_rel), length in sorted(results.items(), key=lambda kv: -kv[1]):
        limit = allowed.get((local, upstream_rel))
        if limit is None:
            mark = "新增"
            problems.append(f"{local} ← {upstream_rel}：{length} 行，基线未登记")
        elif length > limit:
            mark = f"超限(基线 {limit})"
            problems.append(f"{local} ← {upstream_rel}：{length} 行 > 基线 {limit} 行")
        else:
            mark = f"基线内(≤{limit})"
        print(f"{length:>4}  {local}  ←  {upstream_rel}   {mark}")

    print()
    if problems:
        print("license_overlap: 重合超出登记范围，先确认是否构成表达性复制：", file=sys.stderr)
        for problem in problems:
            print(f"  - {problem}", file=sys.stderr)
        print(
            "  确认是事实性/惯用片段后，把它补进 THIRD-PARTY.md 第四节并更新 "
            f"{BASELINE_PATH.name}；否则改写代码。",
            file=sys.stderr,
        )
        return 1

    print(f"license_overlap: {len(results)} 对重合全部在基线内（阈值 {WINDOW} 行）。")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())