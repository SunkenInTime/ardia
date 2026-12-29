import os
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
PATCHES = ROOT / "engine/patches"
ANDROID = ROOT / "apps/android/engine/chromium"
SHARED = {
    "chromium-html-fastpath-character-references.patch",
    "chromium-regexp-interpreter-fallback.patch",
    "chromium-console-flood-limit.patch",
    "chromium-selection-direction-fast-return.patch",
    "chromium-html-fastpath-sectioning-tags.patch",
}


def shared_patches(series):
    selected = []
    for line in series.splitlines():
        fields = line.partition("#")[0].split()
        if len(fields) >= 2 and fields[1] in SHARED:
            if fields[0] != "chromium" or fields[2:] not in ([], ["all"]):
                raise SystemExit(f"Expected a platform-independent Chromium patch: {line}")
            selected.append(fields[1])
    if set(selected) != SHARED or len(selected) != len(SHARED):
        raise SystemExit(f"Check Android patches against the desktop series: {selected}")
    return [PATCHES / name for name in selected]


def gn_args(cpu):
    if cpu not in ("x64", "arm64"):
        raise SystemExit(f"Expected x64 or arm64, got {cpu}")
    flags = [f'target_os="android"', f'target_cpu="{cpu}"']
    for line in (ANDROID / "gn-args.txt").read_text().splitlines():
        stripped = line.strip()
        if stripped:
            flags.append(stripped)
    return " ".join(flags)


def prepare(src):
    patches = shared_patches((PATCHES / "series").read_text())
    for patch in patches:
        result = subprocess.run(
            ["git", "apply", "--verbose", "--whitespace=error", patch],
            cwd=src, env=dict(os.environ, LC_ALL="C", GIT_CEILING_DIRECTORIES=str(src.parent)),
            text=True, stderr=subprocess.PIPE,
        )
        if result.returncode or "offset " in result.stderr or "Skipped patch" in result.stderr:
            raise SystemExit(f"{patch.name}: {result.stderr}")
        print(f"Applied {patch.name}")
    embedder = src / "ardia/android"
    if embedder.exists():
        shutil.rmtree(embedder)
    shutil.copytree(ANDROID / "src", embedder)
    print(f"Staged {embedder}")


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[1] == "--gn-args":
        print(gn_args(sys.argv[2]))
    else:
        prepare(Path(sys.argv[1]).resolve())
