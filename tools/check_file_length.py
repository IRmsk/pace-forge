#!/usr/bin/env python3
"""检查受控代码文件是否超过 1000 行，并守住只降不升的棘轮基线。

工程规范要求单个代码文件保持在 1000 行以内。存量超标文件记录在
`tools/file_length_baseline.json`；基线之外的文件超限即失败，基线内的
文件只能下降——降了要用 `--update` 把收益锁进基线，否则同样失败。
`--update` 只收紧已有基线：新增超限文件或比基线增长的文件会被拒绝，
只有首次创建基线（文件不存在）时才接受全部当前超限文件。

用法：
    python tools/check_file_length.py            # 检查
    python tools/check_file_length.py --update   # 用当前扫描结果收紧基线
    python tools/check_file_length.py --root DIR # 指定被扫描的仓库根

超限、增长或基线可收紧时返回 1，干净返回 0。
"""

from __future__ import annotations

import argparse
import json
import os
import sys
from pathlib import Path

LIMIT = 1000
EXTENSIONS = (".rs", ".ts", ".tsx")
SKIP_DIRS = {
    ".git",
    "target",
    "node_modules",
    "vendor",
    "dist",
    "build",
    ".venv",
    "venv",
    "__pycache__",
    ".cargo",
    ".idea",
    ".vscode",
}
BASELINE_REL = Path("tools") / "file_length_baseline.json"


def repo_root() -> Path:
    """仓库根目录：本脚本位于 `<root>/tools/` 下。"""
    return Path(__file__).resolve().parent.parent


def iter_code_files(root: Path) -> list[Path]:
    """按固定顺序列出受检代码文件，跳过依赖树与构建产物目录。"""
    found: list[Path] = []
    for dirpath, dirnames, filenames in os.walk(root):
        dirnames[:] = sorted(d for d in dirnames if d not in SKIP_DIRS)
        for name in sorted(filenames):
            if name.endswith(EXTENSIONS):
                found.append(Path(dirpath) / name)
    return found


def count_lines(path: Path) -> int:
    """与 `wc -l` 一致：数换行符个数。"""
    return path.read_bytes().count(b"\n")


def scan(root: Path, limit: int = LIMIT) -> dict[str, int]:
    """返回超过上限的文件 -> 行数，键是相对仓库根的 POSIX 路径。"""
    over: dict[str, int] = {}
    for path in iter_code_files(root):
        lines = count_lines(path)
        if lines > limit:
            rel = path.relative_to(root).as_posix()
            over[rel] = lines
    return dict(sorted(over.items()))


def load_baseline(path: Path) -> dict[str, int]:
    """读基线；文件不存在时返回空基线（所有超限都算新增）。"""
    if not path.exists():
        return {}
    data = json.loads(path.read_text(encoding="utf-8"))
    files = data.get("files", {})
    if not isinstance(files, dict):
        raise ValueError("基线的 files 必须是对象")
    return {str(k): int(v) for k, v in files.items()}


def dump_baseline(path: Path, over: dict[str, int]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    payload = {"limit": LIMIT, "files": over}
    with path.open("w", encoding="utf-8", newline="\n") as handle:
        handle.write(json.dumps(payload, ensure_ascii=False, indent=2, sort_keys=True) + "\n")


def check(root: Path, baseline_path: Path, limit: int = LIMIT) -> list[str]:
    """返回问题列表；空列表表示通过。"""
    current = scan(root, limit)
    baseline = load_baseline(baseline_path)
    problems: list[str] = []
    for rel, lines in current.items():
        if rel not in baseline:
            problems.append(f"{rel}: {lines} 行，超过 {limit} 行上限，且不在基线内")
        elif lines > baseline[rel]:
            problems.append(
                f"{rel}: {lines} 行，超过基线 {baseline[rel]} 行（只降不升）"
            )
        elif lines < baseline[rel]:
            problems.append(
                f"{rel}: {lines} 行，低于基线 {baseline[rel]} 行；运行 --update 收紧基线"
            )
    for rel in baseline:
        if rel not in current:
            problems.append(
                f"{rel}: 已不在超限清单（降到上限以内或文件已删除）；运行 --update 收紧基线"
            )
    return problems


def apply_update(
    root: Path, baseline_path: Path, limit: int = LIMIT
) -> tuple[list[str], dict[str, int]]:
    """收紧基线；返回 (被拒绝的条目, 当前扫描结果)。

    基线已存在时，只接受下降与移除；新增超限文件或比基线增长的文件
    一律拒绝，避免在收紧某个文件时顺带放宽其它文件。基线不存在时
    直接按当前扫描结果创建。
    """
    current = scan(root, limit)
    if baseline_path.exists():
        baseline = load_baseline(baseline_path)
        blocked: list[str] = []
        for rel, lines in current.items():
            if rel not in baseline:
                blocked.append(f"{rel}: {lines} 行，是新增超限文件，不能写进基线")
            elif lines > baseline[rel]:
                blocked.append(
                    f"{rel}: {lines} 行，超过基线 {baseline[rel]} 行（只降不升）"
                )
        if blocked:
            return blocked, current
    dump_baseline(baseline_path, current)
    return [], current


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="代码文件行数上限检查（棘轮）")
    parser.add_argument("--root", type=Path, default=repo_root(), help="仓库根目录")
    parser.add_argument(
        "--update", action="store_true", help="用当前扫描结果收紧基线文件"
    )
    args = parser.parse_args(argv)
    root = args.root.resolve()
    baseline_path = root / BASELINE_REL

    if args.update:
        blocked, over = apply_update(root, baseline_path)
        if blocked:
            print("不能更新基线（只降不升）：")
            for item in blocked:
                print(f"  - {item}")
            return 1
        print(f"已写入基线 {baseline_path}（{len(over)} 个超限文件）")
        for rel, lines in over.items():
            print(f"  {lines:5d}  {rel}")
        return 0

    problems = check(root, baseline_path)
    over = scan(root)
    if problems:
        print("文件长度检查未通过：")
        for item in problems:
            print(f"  - {item}")
        print(
            "处理：新文件或增长请拆回 1000 行以内；"
            "存量下降后运行 python tools/check_file_length.py --update 收紧基线。"
        )
        return 1
    print(
        f"文件长度检查通过：{len(over)} 个存量超限文件均未超过基线，"
        f"上限 {LIMIT} 行。"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
