#!/usr/bin/env python3
"""Check everything a release depends on *before* the tag exists.

`git tag` is the only irreversible step in the release: once pushed it is a
remote coordinate that `git describe`, compare links and attestations refer to.
Every assertion about "which version is this and which notes describe it" must
therefore run before it, not after.

CI re-runs this with `--ci` in the version job so a tag that skipped the local
check fails in seconds instead of after a 20-minute build.
"""

from __future__ import annotations

import argparse
import re
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import package_release
import release_notes

TAG_PATTERN = re.compile(r"v\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?")
DATE_PATTERN = re.compile(r"\d{4}-\d{2}-\d{2}")


def fail(errors: list[str]) -> None:
    print("preflight: 发版前检查未通过：", file=sys.stderr)
    for error in errors:
        print(f"  - {error}", file=sys.stderr)
    raise SystemExit(2)


def git(*args: str) -> subprocess.CompletedProcess[str]:
    return subprocess.run(["git", *args], capture_output=True, text=True)


def sections(changelog: str) -> list[tuple[str, str]]:
    """Split a Keep-a-Changelog body into `(heading, body)` pairs."""
    parts = re.split(r"^## ", changelog, flags=re.MULTILINE)[1:]
    out = []
    for part in parts:
        heading, _, body = part.partition("\n")
        out.append((heading.strip(), body))
    return out


def check_changelog(changelog: str, version: str) -> list[str]:
    errors = []
    parsed = sections(changelog)
    if not parsed:
        return ["CHANGELOG.md 里没有 `## ` 版本小节"]

    unreleased = [(h, b) for h, b in parsed if h.startswith("[Unreleased]")]
    if not unreleased:
        errors.append("CHANGELOG.md 缺少 `## [Unreleased]` 小节")
    elif any(line.startswith("- ") for line in unreleased[0][1].splitlines()):
        errors.append(
            "`## [Unreleased]` 里还有条目：发版前把它们移到新版本小节，"
            "否则这些条目要么漏进版本说明，要么被下次发版一起带走"
        )

    released = [(h, b) for h, b in parsed if re.match(r"\[\d+\.\d+\.\d+", h)]
    if not released:
        errors.append("CHANGELOG.md 里没有任何 `[x.y.z] - 日期` 小节")
    else:
        heading = released[0][0]
        expected = f"[{version}]"
        if not heading.startswith(expected):
            errors.append(
                f"最新的已发布小节是 `{heading}`，应为 `{expected} - YYYY-MM-DD`"
                "（顺序按倒序，新版本在最上面）"
            )
        elif not DATE_PATTERN.search(heading):
            errors.append(f"`{heading}` 缺发布日期，写成 `[{version}] - YYYY-MM-DD`")
        if not released[0][1].strip():
            errors.append(f"`{heading}` 是空的")

    if not re.search(rf"^\[{re.escape(version)}\]:\s+\S+$", changelog, re.MULTILINE):
        errors.append(
            f"底部链接表缺 `[{version}]:` 一行，"
            f"指向 `compare/v<上一个版本>...v{version}`（首个版本指向 `releases/tag/v{version}`）"
        )
    unreleased_link = re.search(r"^\[Unreleased\]:\s+(\S+)$", changelog, re.MULTILINE)
    if unreleased_link is None:
        errors.append("底部链接表缺 `[Unreleased]:` 一行")
    elif f"compare/v{version}...HEAD" not in unreleased_link.group(1):
        errors.append(
            f"`[Unreleased]:` 指向 {unreleased_link.group(1)}，"
            f"发版后应改成 `compare/v{version}...HEAD`"
        )
    return errors


def check_notes(tag: str, notes_path: Path) -> list[str]:
    if not notes_path.is_file():
        return [f"缺发版说明 {notes_path.as_posix()}（发布流水线会直接失败）"]
    try:
        release_notes.validate(notes_path.read_text(encoding="utf-8"), tag)
    except SystemExit:
        return [f"{notes_path.as_posix()} 没通过结构检查"]
    return []


def check_git(tag: str, *, ci: bool) -> list[str]:
    errors = []
    if git("rev-parse", "--verify", f"refs/tags/{tag}").returncode == 0:
        errors.append(f"本地已存在 tag {tag}：先确认它是不是打错了，删掉再重来")
    if ci:
        return errors
    dirty = git("status", "--porcelain").stdout.strip()
    if dirty:
        errors.append("工作区有未提交改动：tag 会指向一个别人拉不到的提交")
    head = git("rev-parse", "HEAD").stdout.strip()
    origin = git("rev-parse", "origin/main").stdout.strip()
    if head and origin and head != origin:
        errors.append("HEAD 与 origin/main 不一致：先推送，再打 tag")
    remote = git("ls-remote", "--exit-code", "--tags", "origin", tag)
    if remote.returncode == 0:
        errors.append(f"远端已有 tag {tag}")
    elif remote.returncode not in (0, 2):
        errors.append(f"查询远端 tag 失败：{remote.stderr.strip()}")
    return errors


def check_tag_is_annotated(tag: str) -> list[str]:
    """Annotated tags carry an author and date; lightweight ones are a bare pointer."""
    if git("rev-parse", "--verify", f"refs/tags/{tag}").returncode != 0:
        return []  # 还没打 tag，正常情况
    kind = git("cat-file", "-t", f"refs/tags/{tag}").stdout.strip()
    if kind != "tag":
        return [f"tag {tag} 是轻量 tag：用 `git tag -a {tag} -m \"pace-forge {tag}\"`"]
    return []


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tag", required=True, help="准备发布的 tag，例如 v0.1.17")
    parser.add_argument("--ci", action="store_true", help="跳过工作区/远端检查，只验内容")
    args = parser.parse_args()

    root = package_release.REPO_ROOT
    tag = args.tag.strip()
    if not TAG_PATTERN.fullmatch(tag):
        fail([f"tag `{tag}` 不是 vX.Y.Z 形式"])

    errors: list[str] = []
    version = tag[1:]
    try:
        manifest_version = package_release.package_version(tag)
    except ValueError as error:
        errors.append(str(error))
        manifest_version = version
    if manifest_version == version:
        errors.extend(
            check_changelog(
                (root / "CHANGELOG.md").read_text(encoding="utf-8"),
                version,
            )
        )
    errors.extend(check_notes(tag, root / "docs" / "release-notes" / f"{tag}.md"))
    errors.extend(check_git(tag, ci=args.ci))
    errors.extend(check_tag_is_annotated(tag))

    if errors:
        fail(errors)

    print(f"preflight: {tag} 通过。下一步：")
    print(f"  git tag -a {tag} -m \"pace-forge {tag}\"")
    print("  git push origin main --follow-tags")
    print("publish job 会在 `release` environment 里等你批准后才上传资产。")


if __name__ == "__main__":
    main()
