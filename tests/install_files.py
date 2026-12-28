"""Installing a new worker is all or nothing, and waits for running jobs."""
import fcntl
import importlib.util
import os
import pathlib
import re
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

ROOT = pathlib.Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("replace_files", ROOT / "tools/replace_files.py")
tool = importlib.util.module_from_spec(spec)
spec.loader.exec_module(tool)


class Install(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.base = pathlib.Path(temp.name).resolve() / "base"
        self.stage = self.base / ".install-1"
        (self.stage / "fonts").mkdir(parents=True)
        for name in ["a.py", "lidrelay-runner", "fonts/new.ttf"]:
            (self.stage / name).write_text("new")
        for name in ["a.py", "lidrelay-runner", "models.json"]:
            (self.base / name).write_text("old")

    def state(self):
        return {str(p.relative_to(self.base)): p.read_text() for p in self.base.rglob("*")
                if p.is_file() and ".install-" not in str(p)}

    def test_replaces_everything_and_keeps_settings(self):
        tool.replace(self.base, self.stage)
        self.assertEqual(self.state(), {"a.py": "new", "lidrelay-runner": "new", "fonts/new.ttf": "new", "models.json": "old"})

    def test_a_failure_restores_every_file(self):
        before, real = self.state(), os.replace

        def fail(source, target):
            if pathlib.Path(source).parent == self.stage and pathlib.Path(target).name == "lidrelay-runner":
                raise OSError("disk full")
            return real(source, target)

        with mock.patch.object(tool.os, "replace", fail), self.assertRaises(OSError):
            tool.replace(self.base, self.stage)
        self.assertEqual(self.state(), before)

    def test_an_interrupt_right_after_a_replacement_restores_it(self):
        before, real = self.state(), os.replace
        for name in ["a.py", "new.ttf"]:
            def interrupt(source, target):
                real(source, target)
                if self.stage in pathlib.Path(source).parents and pathlib.Path(target).name == name:
                    raise KeyboardInterrupt

            with self.subTest(name), mock.patch.object(tool.os, "replace", interrupt), self.assertRaises(KeyboardInterrupt):
                tool.replace(self.base, self.stage)
            self.assertEqual(self.state(), before)
            for lost in ["a.py", "lidrelay-runner", "fonts/new.ttf"]:
                (self.stage / lost).write_text("new")

    def test_linked_target_is_refused_before_any_change(self):
        (self.base / "lidrelay-runner").unlink()
        (self.base / "lidrelay-runner").symlink_to(self.base / "models.json")
        with self.assertRaises(SystemExit):
            tool.replace(self.base, self.stage)
        self.assertEqual((self.base / "a.py").read_text(), "old")

    def test_setup_holds_the_lock_new_jobs_wait_for(self):
        """Run the lock section of setup.sh itself against a temporary home."""
        text = (ROOT / "setup.sh").read_text()
        section = re.search(r"(?ms)^# BEGIN lock$(.*?)^# END lock$", text).group(1)
        home = self.base.parent
        job = self.base / "runs/dev-1/run.lock"
        job.parent.mkdir(parents=True)
        job.touch()
        script = f'set -euo pipefail; umask 077; HOME="{home}"; base="{self.base}"; python="{sys.executable}"\n{section}\necho ready; read -r _'

        def start():
            return subprocess.Popen(["bash", "-c", script], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                    stderr=subprocess.PIPE, text=True)

        with job.open() as running:
            fcntl.flock(running, fcntl.LOCK_SH)
            busy = start()
            self.assertIn("Wait for active jobs", busy.communicate("\n")[1])
            self.assertNotEqual(busy.returncode, 0)
        setup = start()
        self.assertEqual(setup.stdout.readline(), "ready\n")
        with (home / ".local/share/.lidrelay-updates/active").open() as lock:
            with self.assertRaises(BlockingIOError):
                fcntl.flock(lock, fcntl.LOCK_SH | fcntl.LOCK_NB)
            setup.communicate("\n")
            fcntl.flock(lock, fcntl.LOCK_SH | fcntl.LOCK_NB)


class ToolRefusal(unittest.TestCase):
    def test_reason_is_shown_without_credentials(self):
        spec = importlib.util.spec_from_file_location("extension_tools", ROOT / "extension_tools.py")
        tools = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(tools)
        text = tools.refusal({"content": [{"type": "text", "text": "Repo not found\nAuthorization: Bearer abc.def token=xyz " + "A" * 40}]})
        self.assertTrue(text.startswith("Repo not found"))
        for hidden in ["abc.def", "xyz", "A" * 40, "\n"]:
            self.assertNotIn(hidden, text)
        self.assertEqual(tools.refusal({}), "no reason given")


if __name__ == "__main__":
    unittest.main()
