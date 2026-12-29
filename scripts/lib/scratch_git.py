import atexit
import os
import pathlib
import shutil
import subprocess
import tempfile

FOLDER = pathlib.Path(tempfile.mkdtemp(prefix="scratch-git-"))
atexit.register(shutil.rmtree, FOLDER)

SCRATCH_GIT_CONFIG = str(FOLDER / "config")
pathlib.Path(SCRATCH_GIT_CONFIG).write_text("[maintenance]\n\tauto = false\n[gc]\n\tauto = 0\n[receive]\n\tautogc = false\n")
os.environ["GIT_CONFIG_GLOBAL"] = SCRATCH_GIT_CONFIG

TIED_TO_ONE_REPOSITORY = subprocess.check_output(["git", "rev-parse", "--local-env-vars"], text=True).split() if shutil.which("git") else []
for name in TIED_TO_ONE_REPOSITORY:
    if not name.startswith("GIT_CONFIG_"):
        os.environ.pop(name, None)
