import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name("check_file_length.py").resolve()
BASELINE = Path("tools") / "file_length_baseline.json"


class FileLengthCheckTest(unittest.TestCase):
    def setUp(self) -> None:
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.env = {"PYTHONIOENCODING": "utf-8", "PATH": ""}

    def write(self, rel: str, lines: int, trailing_newline: bool = True) -> Path:
        path = self.root / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        text = "\n".join(f"line {i}" for i in range(lines))
        if trailing_newline:
            text += "\n"
        path.write_text(text, encoding="utf-8")
        return path

    def run_check(self, *args: str) -> subprocess.CompletedProcess[str]:
        return subprocess.run(
            [sys.executable, str(SCRIPT), "--root", str(self.root), *args],
            cwd=self.root,
            env=self.env,
            capture_output=True,
            text=True,
            encoding="utf-8",
        )

    def test_file_at_limit_passes_and_one_over_fails(self) -> None:
        self.write("src/ok.rs", 1000)
        result = self.run_check()
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

        self.write("src/too_long.rs", 1001)
        result = self.run_check()
        self.assertEqual(result.returncode, 1)
        self.assertIn("src/too_long.rs: 1001 行", result.stdout)

    def test_line_count_matches_wc_l(self) -> None:
        # 没有结尾换行的 1001 行文本只有 1000 个换行符，与 wc -l 一样算 1000 行。
        self.write("src/no_newline.rs", 1001, trailing_newline=False)
        result = self.run_check()
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def test_excluded_dirs_and_other_extensions_are_ignored(self) -> None:
        for rel in (
            "web/dist/assets/app.js",
            "web/dist/assets/app.ts",
            "web/node_modules/pkg/index.ts",
            "target/debug/gen.rs",
            "docs/big.md",
        ):
            self.write(rel, 2000)
        result = self.run_check()
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def test_ratchet_only_tightens(self) -> None:
        self.write("src/legacy.rs", 1500)
        self.write("src/ok.tsx", 1000)
        result = self.run_check("--update")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertTrue((self.root / BASELINE).exists())
        result = self.run_check()
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

        # 基线内文件增长：失败。
        self.write("src/legacy.rs", 1501)
        result = self.run_check()
        self.assertEqual(result.returncode, 1)
        self.assertIn("src/legacy.rs: 1501 行，超过基线 1500 行", result.stdout)

        # 基线内文件下降：同样失败，提示收紧基线。
        self.write("src/legacy.rs", 1400)
        result = self.run_check()
        self.assertEqual(result.returncode, 1)
        self.assertIn("低于基线 1500 行", result.stdout)
        result = self.run_check("--update")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        result = self.run_check()
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

        # 降到上限以内后，旧基线条目成为陈旧项，同样要求更新。
        self.write("src/legacy.rs", 900)
        result = self.run_check()
        self.assertEqual(result.returncode, 1)
        self.assertIn("已不在超限清单", result.stdout)
        result = self.run_check("--update")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        result = self.run_check()
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def test_new_offender_with_existing_baseline_fails(self) -> None:
        self.write("src/legacy.rs", 1500)
        self.assertEqual(self.run_check("--update").returncode, 0)
        self.write("src/new.rs", 1200)
        result = self.run_check()
        self.assertEqual(result.returncode, 1)
        self.assertIn("src/new.rs: 1200 行，超过 1000 行上限，且不在基线内", result.stdout)

    def test_update_refuses_new_or_grown_offenders(self) -> None:
        self.write("src/a.rs", 1500)
        self.write("src/b.rs", 1500)
        self.assertEqual(self.run_check("--update").returncode, 0)
        # 收紧 A 的同时，B 增长、C 是新增超限文件：整个更新必须被拒绝。
        self.write("src/a.rs", 1400)
        self.write("src/b.rs", 1501)
        self.write("src/c.rs", 1200)
        result = self.run_check("--update")
        self.assertEqual(result.returncode, 1)
        self.assertIn("src/b.rs: 1501 行，超过基线 1500 行", result.stdout)
        self.assertIn("src/c.rs: 1200 行，是新增超限文件", result.stdout)
        baseline = json.loads((self.root / BASELINE).read_text(encoding="utf-8"))
        self.assertEqual(
            baseline["files"], {"src/a.rs": 1500, "src/b.rs": 1500}
        )
        # 去掉增长和新增后，只收紧 A 可以通过。
        self.write("src/b.rs", 1500)
        (self.root / "src/c.rs").unlink()
        result = self.run_check("--update")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        baseline = json.loads((self.root / BASELINE).read_text(encoding="utf-8"))
        self.assertEqual(
            baseline["files"], {"src/a.rs": 1400, "src/b.rs": 1500}
        )


if __name__ == "__main__":
    unittest.main()
