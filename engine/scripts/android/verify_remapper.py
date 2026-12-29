import subprocess
import sys
import tempfile
from pathlib import Path
from zipfile import ZipFile

from bundle import remap


def verify(asm):
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        source = root / "Page.java"
        curve = root / "FastOutExtraSlowInInterpolator.java"
        curve.write_text("package androidx.interpolator.view.animation; public class FastOutExtraSlowInInterpolator {}")
        source.write_text("package org.chromium; class R { static class id {} } "
                          "class Page { R.id field; androidx.interpolator.view.animation.FastOutExtraSlowInInterpolator curve; }")
        subprocess.run(["javac", "-d", root, source, curve], check=True)
        fixture = root / "input.jar"
        output = root / "output.jar"
        with ZipFile(fixture, "w") as jar:
            for path in root.rglob("*.class"):
                data = bytearray(path.read_bytes())
                data[6:8] = (69).to_bytes(2, "big")
                jar.writestr(str(path.relative_to(root)), data)
            jar.writestr("_COROUTINE/ArtificialStackFrames.class", b"not owned by Chromium")
        remap(asm, output, fixture)
        with ZipFile(output) as jar:
            if jar.namelist() != ["org/chromium/Page.class"]:
                raise ValueError("Expected only the Chromium class")
            page = jar.read("org/chromium/Page.class")
            for reference in (b"Lcom/ardia/chromium/R$id;", b"Lcom/ardia/android/ChromiumEmphasizedInterpolator;"):
                if reference not in page:
                    raise ValueError(f"Missing remapped reference {reference}")


if __name__ == "__main__":
    verify(Path(sys.argv[1]))
