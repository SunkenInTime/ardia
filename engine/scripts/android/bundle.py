import subprocess
import sys
import tempfile
import xml.etree.ElementTree as ET
from pathlib import Path
from zipfile import ZipFile, ZIP_DEFLATED

ANDROID = "{http://schemas.android.com/apk/res/android}"
ET.register_namespace("android", ANDROID[1:-1])
FORBIDDEN_LIBS = ("libtest_trace_processor.so", "libcontent_shell_content_view.so")


def manifest(source):
    root = ET.Element("manifest", package="com.ardia.chromium")
    app = ET.SubElement(root, "application")
    shell = ET.parse(source).find("application")
    for key in ("zygotePreloadName", "zygotePreloadNativeLib"):
        if ANDROID + key in shell.attrib:
            app.set(ANDROID + key, shell.attrib[ANDROID + key])
    for node in shell:
        name = node.get(ANDROID + "name", "")
        if node.tag == "service" and name.startswith("org.chromium.content.app."):
            if node.get(ANDROID + "exported") != "false":
                raise ValueError(name)
            app.append(node)
        if node.tag == "meta-data" and name == "org.chromium.content.browser.NUM_PRIVILEGED_SERVICES":
            app.append(node)
    if not any(s.get(ANDROID + "isolatedProcess") == "true" for s in app.findall("service")):
        raise ValueError("No isolated renderer service")
    return ET.tostring(root)


def remap(asm, output, *sources):
    subprocess.run(["java", "-cp", str(asm / "*"),
                    Path(__file__).with_name("ResourceNames.java"), output, *sources], check=True)


def bundle(out, abi, destination, asm):
    destination.mkdir(parents=True, exist_ok=True)
    apk_jar = out / "obj/ardia/android/ardia_chromium_apk.javac.jar"
    config = out / "gen/ardia/android/ardia_chromium_manifest/AndroidManifest.xml"
    with tempfile.TemporaryDirectory() as tmp, ZipFile(out / "ArdiaChromiumJava.aar") as java, \
            ZipFile(out / "apks/ArdiaChromium.apk") as apk, \
            ZipFile(destination / "ArdiaChromium.aar", "w", ZIP_DEFLATED) as aar:
        classes = Path(tmp) / "remapped.jar"
        remap(asm, classes, java.extract("classes.jar", tmp), apk_jar)
        with ZipFile(classes) as jar:
            for name in ["org/chromium/ardia/ArdiaTabManager",
                         "org/chromium/build/NativeLibraries"]:
                jar.getinfo(name + ".class")
        aar.write(classes, "classes.jar")
        aar.writestr("AndroidManifest.xml", manifest(config))
        for name in java.namelist():
            if name.startswith("res/") or name == "R.txt":
                aar.writestr(name, java.read(name))
        apk.getinfo(f"lib/{abi}/libardia_chromium.so")
        apk.getinfo("assets/ardia_chromium.pak")
        for name in apk.namelist():
            if any(name.endswith(lib) for lib in FORBIDDEN_LIBS):
                raise ValueError(f"Unexpected test or shell library in Chromium APK: {name}")
            if name.startswith(("assets/", f"lib/{abi}/")):
                aar.writestr("jni/" + name[4:] if name.startswith("lib/") else name, apk.read(name))
    (destination / "abi").write_text(abi)
    version = dict(line.split("=") for line in (out.parents[1] / "chrome/VERSION").read_text().splitlines())
    (destination / "version").write_text(".".join(version[k] for k in ("MAJOR", "MINOR", "BUILD", "PATCH")))


if __name__ == "__main__":
    bundle(Path(sys.argv[1]), sys.argv[2], Path(sys.argv[3]), Path(sys.argv[4]))
