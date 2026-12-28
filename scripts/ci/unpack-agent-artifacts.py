import os
import pathlib
import shutil
import sys
import tarfile
import zlib

MAC_METADATA = b"\x00\x05\x16\x07"


class Refused(tarfile.TarError):
    pass


class Room:
    def __init__(self, megabytes):
        self.megabytes = megabytes
        self.left = megabytes << 20

    def take(self, size):
        self.left -= size
        if self.left < 0:
            raise Refused(f"the artifacts of one run unpack to more than {self.megabytes} MB")


class Archive(tarfile.TarFile):
    room = None

    def makefile(self, tarinfo, targetpath):
        self.room.take(tarinfo.size)
        super().makefile(tarinfo, targetpath)


def checked(member, into):
    if member.size < 0:
        raise Refused(f"{member.name!r} has a negative size")
    if member.name.startswith("/"):
        raise tarfile.AbsolutePathError(member)
    if member.islnk() and os.path.islink(os.path.join(into, member.linkname)):
        raise Refused(f"{member.name!r} is a hard link to a symbolic link")
    return tarfile.data_filter(member, into)


def drop_mac_metadata(opened):
    for path in list(opened.rglob("._*")):
        if path.is_symlink() or not path.is_file():
            continue
        with path.open("rb") as file:
            found = file.read(len(MAC_METADATA))
        if found == MAC_METADATA:
            path.unlink()


def unpack(packed, name, room):
    folder = packed.parent
    if any(entry != packed for entry in folder.iterdir()):
        return f"{name} already has its files"
    before = room.left
    opened = folder.with_name(f".{folder.name}")
    shutil.rmtree(opened, ignore_errors=True)
    opened.mkdir()
    try:
        with Archive.open(packed, "r:gz") as archive:
            archive.room = room
            archive.extractall(opened, filter=checked)
        drop_mac_metadata(opened)
    except BaseException:
        shutil.rmtree(opened, ignore_errors=True)
        room.left = before
        raise
    if os.path.lexists(opened / packed.name):
        shutil.rmtree(opened)
        room.left = before
        return f"::warning::{name} holds its own {packed.name}, so it stays packed: unpack it into another folder"
    packed.rename(opened / packed.name)
    shutil.rmtree(folder)
    opened.rename(folder)
    return f"{name} unpacked"


def main(downloads):
    failed = False
    room = Room(int(os.environ["AGENT_UNPACK_LIMIT_MB"]))
    for packed in sorted(pathlib.Path(downloads).glob("*/agent-check-*/artifact.tgz")):
        name = packed.parent.relative_to(downloads).as_posix()
        try:
            print(unpack(packed, name, room))
        except (tarfile.TarError, zlib.error, EOFError, OSError) as problem:
            failed = True
            print(f"::error::couldn't unpack {name}: {problem}")
    return failed


sys.exit(main(sys.argv[1]))
