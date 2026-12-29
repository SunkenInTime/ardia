import hashlib
import importlib.util
import pathlib
import shutil
import subprocess
import sys
import tempfile
import unittest

ENGINE = pathlib.Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ENGINE))
import series_base  # noqa: E402

spec = importlib.util.spec_from_file_location("series_zero_fuzz", ENGINE / "series-zero-fuzz.py")
checker = importlib.util.module_from_spec(spec)
spec.loader.exec_module(checker)

HARNESS = pathlib.Path(__file__).resolve().parent / "canvas_noise"
HELPER = "third_party/blink/renderer/core/helium_noise/canvas_noising_helper.cc"
LIMITS_PATCH = "chromium-helium-canvas-noise-keeps-channel-limits.patch"
BLOCKS_PATCH = "chromium-helium-canvas-noise-in-blocks.patch"
PIXEL_CODE = ("int GetSignedNoiseValue(", "int GetNonZeroSignedNoiseValue(", "RgbNoise GetSmoothRgbNoiseVector(",
              "RgbNoise GetFullRgbNoiseVector(", "RgbNoise GetRgbNoiseVector(", "uint64_t MixCanvasCoordinateSeed(",
              "bool IsChannelAtLimit(", "void HeliumNoisePixel(", "uint8_t QuantizeFloatChannel(",
              "std::array<uint8_t, 4u> QuantizeFloatPixel(", "uint32_t QuantizedFloatPixelValue(",
              "void HeliumNoiseFloatPixel(", "base::span<uint8_t, kPixelBytes> GetPixel(",
              "size_t CheckedPixelStorageSize(", "Vector<uint32_t> QuantizePixels(")
READ_LOOPS = ("wtf_size_t PixelIndex(", "void HeliumNoisePixelBuffer(")
REQUIRED = tuple(name for name in PIXEL_CODE if name != "bool IsChannelAtLimit(")
WARNINGS = ["-Wall", "-Wextra", "-Werror", "-Wno-unused-const-variable", "-Wno-unused-function"]
SANITIZERS = ["-g", "-O2", "-fsanitize=address,undefined", "-fno-sanitize-recover=all", "-fno-omit-frame-pointer"]


def compiler():
    return shutil.which("clang++") or shutil.which("g++")


def pixel_code(source):
    lines = source.splitlines()
    first = next((n for n, line in enumerate(lines) if line.startswith(PIXEL_CODE[0])), None)
    if first is None:
        raise AssertionError(f"{HELPER} has no {PIXEL_CODE[0]!r}: Helium's pixel code moved")
    constants = [line for line in lines[:first] if line.startswith(("constexpr ", "using RgbBytes", "using RgbNoise"))]
    unfinished = [line for line in constants if not line.endswith(";")]
    if unfinished:
        raise AssertionError(f"{HELPER}: a constant spans lines, which pixel_code doesn't read: {unfinished[0]}")
    functions, found, body = [], set(), None
    for previous, line in zip(["", *lines], lines):
        if body is None:
            signature = next((name for name in PIXEL_CODE if line.startswith(name)), None)
            if signature:
                found.add(signature)
                body = [previous, line] if previous.startswith("template ") else [line]
            continue
        body.append(line)
        if line == "}":
            functions.append("\n".join(body))
            body = None
    missing = [name for name in REQUIRED if name not in found]
    if missing or body is not None:
        raise AssertionError(f"{HELPER}: can't find whole functions {missing or [body[0]]}")
    return "\n".join(constants) + "\n\n" + "\n\n".join(functions) + "\n"


def read_code(source):
    lines = source.splitlines()
    first, last = (next((n for n, line in enumerate(lines) if line.startswith(name)), None) for name in READ_LOOPS)
    if first is None or last is None or first > last:
        raise AssertionError(f"{HELPER}: can't find the code from {READ_LOOPS[0]!r} to {READ_LOOPS[1]!r}")
    end = lines.index("}", last) + 1
    return pixel_code(source) + "\n" + "\n".join(lines[first:end]) + "\n"


def read_member(tarball, path):
    manifest = series_base.read_manifest(tarball)
    want = manifest["files"].get(path)
    if want is None:
        raise AssertionError(f"{tarball} doesn't hold {path}: {checker.REPACK}")
    with series_base.open_archive(tarball) as tar:
        for member in series_base.members(tar, tarball):
            if member.name == series_base.FILES_ROOT + path and member.isfile():
                data = tar.extractfile(member).read(member.size)
                if hashlib.sha256(data).hexdigest() != want.get("sha256"):
                    raise AssertionError(f"{tarball}: {path} doesn't match its manifest's sha256")
                return data
    raise AssertionError(f"{tarball}: its manifest lists {path}, but it doesn't hold it")


def helper_versions(platform, scratch):
    ident = series_base.identity(platform)
    row = series_base.find_row(ident)
    if row is None:
        raise AssertionError(checker.stale_message(ident))
    tarball = checker.fetch(row, series_base.default_cache(), checker.DEFAULT_REPO)
    before = read_member(tarball, HELPER)
    tree = scratch / platform
    (tree / HELPER).parent.mkdir(parents=True)
    (tree / HELPER).write_bytes(before)
    steps = series_base.load_series().read_series(platform)
    touching = [step for step in steps if HELPER in (path for path, _ in step.paths())]
    for step in touching:
        if step.kind != "chromium":
            raise AssertionError(f"{step.name} writes {HELPER} as a layer; this test reads only patches")
        problems, offsets = checker.apply_strict(step.patch, str(tree))
        if problems or offsets:
            raise AssertionError(f"{step.name} doesn't apply exactly to {platform}'s base: {problems or offsets}")
    return before.decode(), (tree / HELPER).read_text(), [step.name for step in touching]


def build_and_run(test, before, after, directory):
    generated = directory / "generated"
    generated.mkdir()
    (generated / "before.inc").write_text(pixel_code(before))
    (generated / "after.inc").write_text(read_code(after))
    executable = directory / "canvas_noise_limits"
    compiled = subprocess.run(
        [compiler(), "-std=c++20", *WARNINGS, *SANITIZERS, "-I", str(HARNESS), "-I", str(generated),
         str(HARNESS / "harness.cc"), "-o", str(executable)],
        capture_output=True, text=True, timeout=300)
    test.assertEqual(compiled.returncode, 0, compiled.stderr)
    result = subprocess.run([str(executable)], capture_output=True, text=True, timeout=300)
    test.assertEqual(result.returncode, 0, result.stdout + result.stderr)
    test.assertIn("canvas noise limits: ", result.stdout)
    test.assertIn("reads compared with the plain loop: ", result.stdout)
    return result.stdout


class CanvasNoiseLimitsTests(unittest.TestCase):
    def test_pixel_code_extraction_reads_whole_functions_and_constants(self):
        source = "\n".join([
            "constexpr int kMaxAlphaNoise = 1;",
            "using RgbNoise = std::array<int, 3>;",
            "int Unrelated() {",
            "  return 1;",
            "}",
            *(f"{name}) {{\n}}" for name in PIXEL_CODE),
        ])
        code = pixel_code(source)
        self.assertIn("constexpr int kMaxAlphaNoise = 1;\nusing RgbNoise", code)
        self.assertIn("void HeliumNoiseFloatPixel(", code)
        self.assertNotIn("Unrelated", code)
        with self.assertRaisesRegex(AssertionError, "HeliumNoiseFloatPixel"):
            pixel_code(source.replace("void HeliumNoiseFloatPixel(", "void Renamed("))

    def test_channel_limits_hold_and_other_channels_keep_heliums_noise(self):
        if compiler() is None:
            self.fail("clang++ or g++ is required to build the canvas noise harness")
        tested = {}
        with tempfile.TemporaryDirectory(prefix="ardia-canvas-noise-") as scratch:
            scratch = pathlib.Path(scratch)
            for platform in ("linux", "mac"):
                with self.subTest(platform=platform):
                    before, after, touching = helper_versions(platform, scratch)
                    self.assertEqual(touching, [LIMITS_PATCH, BLOCKS_PATCH])
                    self.assertNotEqual(before, after)
                    if (before, after) in tested.values():
                        continue
                    tested[platform] = (before, after)
                    directory = scratch / f"build-{platform}"
                    directory.mkdir()
                    build_and_run(self, before, after, directory)


if __name__ == "__main__":
    unittest.main()
