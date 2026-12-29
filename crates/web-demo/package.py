import base64
import hashlib
import re
import subprocess
import sys
import tempfile
from pathlib import Path

repo = Path(__file__).resolve().parents[2]
directory = repo / "target/ardia-web-demo"
directory.mkdir(parents=True, exist_ok=True)
source = Path(sys.argv[1]).resolve()
with tempfile.TemporaryDirectory(dir=directory) as staging:
    subprocess.run(
        [
            "wasm-bindgen",
            "--target",
            "web",
            "--no-typescript",
            "--remove-name-section",
            "--remove-producers-section",
            "--out-dir",
            staging,
            "--out-name",
            "ardia_web_demo",
            source,
        ],
        check=True,
    )
    stage = Path(staging)
    module = stage / "ardia_web_demo_bg.wasm"
    digest = hashlib.sha256(module.read_bytes()).digest()
    version = digest.hex()[:8]
    integrity = "sha256-" + base64.b64encode(digest).decode()
    filename = f"ardia_web_demo_bg.{version}.wasm"
    html = (repo / "apps/site/public/demo/index.html").read_text()
    html = re.sub(
        r'const WASM_PATH = ".*?";', f'const WASM_PATH = "./local/{filename}";', html
    )
    html = re.sub(
        r'const WASM_INTEGRITY = ".*?";', f'const WASM_INTEGRITY = "{integrity}";', html
    )
    html = re.sub(
        r'import init(?:\s*,\s*\{[^}]*\})? from ".*?";',
        f'import init, {{ name_page, restart_story, show_change }} from "./local/ardia_web_demo.{version}.js";',
        html,
    )
    html = re.sub(
        r"      async function selectSidebarAddress.*?      readyTimer =",
        "      readyTimer =",
        html,
        flags=re.DOTALL,
    )
    html = re.sub(
        r"function modifiers\(event\).*?      readyTimer =",
        "      readyTimer =",
        html,
        flags=re.DOTALL,
    )
    html = html.replace(
        '            if (sidebarAddress) await selectSidebarAddress(frame.querySelector("canvas"));',
        "",
    )
    client = (repo / "apps/site/scripts/demo-client.js").read_text()
    views = (
        client.replace("export function connectPage", "function connectPage")
        + "\n"
        + Path(__file__).with_name("web_views.js").read_text()
    )
    html = html.replace(
        "      readyTimer = window.setTimeout",
        views + "\n      readyTimer = window.setTimeout",
    )
    if (
        "window.ardiaMountPages" not in html
        or filename not in html
        or integrity not in html
    ):
        raise ValueError("Unexpected Ardia demo loader")
    module.replace(directory / filename)
    (stage / "ardia_web_demo.js").replace(directory / f"ardia_web_demo.{version}.js")
    (stage / "candidate.html").write_text(html)
    (stage / "candidate.html").replace(directory / "candidate.html")
    print(directory / filename)
