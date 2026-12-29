import os
import sys
from pathlib import Path
from zipfile import ZIP_STORED, ZipFile

FORBIDDEN = (
    "libtest_trace_processor.so",
    "libcontent_shell_content_view.so",
    "assets/content_shell.pak",
)


def check(system, bundled, abi):
    library = "libardia_chromium.so"
    with ZipFile(system) as app:
        if any(path.endswith(library) for path in app.namelist()):
            raise ValueError("The default app bundled Chromium")
    with ZipFile(bundled) as app:
        names = app.namelist()
        for unwanted in FORBIDDEN:
            if any(path.endswith(unwanted) for path in names):
                raise ValueError(f"Unexpected Content Shell or test artifact: {unwanted}")
        libraries = [path for path in names if path.endswith(library)]
        if libraries != [f"lib/{abi}/{library}"]:
            raise ValueError(f"Unexpected Chromium ABIs: {libraries}")
        app.getinfo(f"lib/{abi}/libardia_mobile.so")
        with app.open(libraries[0]) as native:
            if native.read(4) != b"\x7fELF":
                raise ValueError(f"Invalid native Chromium library: {libraries[0]}")
        for path in [libraries[0], "assets/ardia_chromium.pak", "assets/icudtl.dat"]:
            entry = app.getinfo(path)
            if not entry.file_size or entry.compress_type != ZIP_STORED:
                raise ValueError(f"Missing or compressed Chromium data: {path}")
    before, after = system.stat().st_size, bundled.stat().st_size
    delta = after - before
    mb = 1024 * 1024
    report = (
        f"Android {abi} debug APK: WebView {before:,} B ({before / mb:.1f} MiB), "
        f"Chromium {after:,} B ({after / mb:.1f} MiB), "
        f"delta {delta:+,} B ({delta / mb:+.1f} MiB)."
    )
    print(report)
    if "GITHUB_STEP_SUMMARY" in os.environ:
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as summary:
            print(report, file=summary)


if __name__ == "__main__":
    check(Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3])
