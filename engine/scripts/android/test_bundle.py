import io
from contextlib import redirect_stdout
from unittest.mock import patch
import tempfile
import unittest
import xml.etree.ElementTree as ET
from pathlib import Path
from zipfile import ZipFile, ZIP_DEFLATED

from bundle import ANDROID, manifest
from check_apk import check


class AndroidBundleTest(unittest.TestCase):
    def test_engine_manifest_only_imports_child_services(self):
        source = """<manifest xmlns:android="http://schemas.android.com/apk/res/android">
          <uses-permission android:name="android.permission.CAMERA" />
          <application android:name="com.ardia.chromium.UnusedApp">
            <activity android:name="com.ardia.chromium.UnusedActivity" android:exported="true"/>
            <service android:name="org.chromium.content_shell_apk.TestChildProcessService0"/>
            <service android:name="org.chromium.content.app.SandboxedProcessService0"
                android:isolatedProcess="true" android:exported="false"/>
          </application></manifest>"""
        result = ET.fromstring(manifest(io.StringIO(source)))
        self.assertIsNone(result.find("uses-permission"))
        self.assertNotIn(ANDROID + "name", result.find("application").attrib)
        self.assertEqual([node.tag for node in result.find("application")], ["service"])
        for attr in ('android:exported="false"', 'android:isolatedProcess="true"'):
            with self.assertRaises(ValueError):
                manifest(io.StringIO(source.replace(attr, "")))

    def test_production_isolation_and_uncompressed_engine_payload(self):
        with tempfile.TemporaryDirectory() as folder:
            base = Path(folder) / "webview.apk"
            preview = Path(folder) / "chromium.apk"
            with ZipFile(base, "w"):
                pass
            with ZipFile(preview, "w") as apk:
                apk.writestr("lib/x86_64/libardia_chromium.so", b"\x7fELF")
                apk.writestr("lib/x86_64/libardia_mobile.so", b"\x7fELF")
                apk.writestr("assets/ardia_chromium.pak", b"data")
                apk.writestr("assets/icudtl.dat", b"data")
            with patch.dict("os.environ", {"GITHUB_STEP_SUMMARY": str(Path(folder) / "summary")}), redirect_stdout(io.StringIO()):
                check(base, preview, "x86_64")
            for forbidden in (
                "lib/x86_64/libtest_trace_processor.so",
                "lib/x86_64/libcontent_shell_content_view.so",
                "assets/content_shell.pak",
            ):
                dirty = Path(folder) / f"dirty-{Path(forbidden).name}.apk"
                with ZipFile(dirty, "w") as apk:
                    apk.writestr("lib/x86_64/libardia_chromium.so", b"\x7fELF")
                    apk.writestr("lib/x86_64/libardia_mobile.so", b"\x7fELF")
                    apk.writestr("assets/ardia_chromium.pak", b"data")
                    apk.writestr("assets/icudtl.dat", b"data")
                    apk.writestr(forbidden, b"\x7fELF")
                with self.assertRaisesRegex(ValueError, Path(forbidden).name):
                    check(base, dirty, "x86_64")
            with self.assertRaises(ValueError):
                check(preview, preview, "x86_64")
            with self.assertRaises(ValueError):
                check(base, preview, "arm64-v8a")
            with ZipFile(preview, "w", ZIP_DEFLATED) as apk:
                apk.writestr("lib/x86_64/libardia_chromium.so", b"\x7fELF")
                apk.writestr("lib/x86_64/libardia_mobile.so", b"\x7fELF")
                apk.writestr("assets/ardia_chromium.pak", b"data")
                apk.writestr("assets/icudtl.dat", b"data")
            with self.assertRaisesRegex(ValueError, "compressed"):
                check(base, preview, "x86_64")
