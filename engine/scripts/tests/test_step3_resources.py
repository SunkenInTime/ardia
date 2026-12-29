import importlib.util
import pathlib
import re
import subprocess
import sys
import tempfile
import types
import unittest
from unittest import mock

ENGINE = pathlib.Path(__file__).resolve().parents[1]
sys.path[:0] = [str(ENGINE), str(ENGINE.parents[1] / "scripts/lib")]
import scratch_git  # noqa: E402, F401
import series_base  # noqa: E402


def load(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


packer = load("series_base_pack_resources", ENGINE / "series-base-pack.py")
helium = load("helium_step3_resources", series_base.BUILD / "03-helium.py")

TREE = ["art/a.json", "art/a.jsonx", "art/.hidden.json", "art/deep/a.json", "art/deep/er/a.json", "art/a[1].json",
        "img/default_100_percent/common/pay_in.png", "img/default_200_percent/common/pay_in@2x.png",
        "img/default_100_percent/common/PAY_other.png", "img/default_100_percent/other/pay_in.png",
        "img/default_100_percent/common/sub/pay_in.png", "img/plain.png", "chromium/art/a.json"]
DESTINATIONS = ["art/*.json", "art/**/*.json", "art/**/a.json", "**/a.json", "art/?.json", "art/a[[]1].json",
                "art/[ab].json", "img/default_*_percent/common/pay_*.png", "img/*/common/pay_in.png", "img/plain.png",
                "./art/*.json", "*/a.json"]


class Step3Resources(unittest.TestCase):
    def setUp(self):
        self.dir = pathlib.Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.helium = self.dir / "helium"
        (self.helium / "resources").mkdir(parents=True)

    def git(self, *args):
        command = ["git", "-C", self.helium, "-c", "user.email=t@t", "-c", "user.name=t", *args]
        return subprocess.run(command, check=True, capture_output=True, text=True).stdout.strip()

    def pin(self, files):
        for name, text in files.items():
            target = self.helium / name
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text(text)
        self.git("init", "-q")
        self.git("add", ".")
        self.git("commit", "-qm", "pinned")
        return [(str(self.helium), self.git("rev-parse", "HEAD"))]

    def written_by_step_3(self, listing):
        tree = self.dir / "tree"
        for path in TREE:
            (tree / path).parent.mkdir(parents=True, exist_ok=True)
            (tree / path).write_text("chromium")
        (self.helium / "resources/stub").write_text("stub")
        source = self.helium / "resources/one.txt"
        source.write_text(listing)
        helium.copy_resources(types.SimpleNamespace(tree=tree), source, [self.helium / "resources"])
        return {path for path in TREE if (tree / path).read_text() == "stub"}

    def test_a_destination_names_exactly_the_files_step_3_writes_for_it(self):
        for destination in DESTINATIONS:
            with self.subTest(destination=destination):
                listing = f"# {TREE[-1]}\n\nstub {destination}\n"
                written = self.written_by_step_3(listing)
                self.assertTrue(written)
                self.assertEqual({path for path in TREE if packer.resources_write(listing, path)}, written)

    def test_a_file_step_3_replaces_through_a_wildcard_needs_a_repack(self):
        checkouts = self.pin({"resources/helium_resources.txt":
                              "stub art/*.json\nstub img/default_*_percent/**/*.png\n"})
        blocked = packer.step3_blockers(TREE, checkouts, named=set())
        self.assertEqual(set(blocked), {"art/a.json", "art/.hidden.json", "art/a[1].json", *(
            path for path in TREE if path.startswith("img/default_"))})
        self.assertEqual(blocked["art/a.json"],
                         "art/a.json: step 3 may change it (helium/resources/helium_resources.txt names it)")

    def test_a_file_step_3_copies_from_heliums_own_sources_needs_a_repack(self):
        checkouts = self.pin({"chromium/components/helium/new.cc": "helium\n"})
        paths = ["components/helium/new.cc", "components/helium/other.cc"]
        blocked = packer.step3_blockers(paths, checkouts, named=set())
        self.assertEqual(blocked, {"components/helium/new.cc":
                                   "components/helium/new.cc: step 3 may change it (helium/chromium names it)"})

    def test_ardias_own_list_reads_wildcards_the_same_way(self):
        checkouts = self.pin({"resources/helium_resources.txt": "# none\n"})
        build = self.dir / "build"
        build.mkdir()
        (build / "ardia_resources.txt").write_text("icons/stub art/*.json\n")
        with mock.patch.object(series_base, "BUILD", build):
            self.assertEqual(packer.helium_mentions(checkouts, "art/a.json"), ["ardia_resources.txt"])
            self.assertEqual(packer.helium_mentions(checkouts, "art/deep/a.json"), [])

    def test_step_3_still_reads_the_lists_and_sources_this_check_knows(self):
        text = (series_base.BUILD / "03-helium.py").read_text()
        read = set(re.findall(r"copy_resources\(ctx, ctx\.hc / '([^']+)'", text))
        self.assertEqual(read, {packer.HELIUM_RESOURCES})
        self.assertEqual(helium.HELIUM_SOURCES, packer.HELIUM_SOURCES)


if __name__ == "__main__":
    unittest.main()
