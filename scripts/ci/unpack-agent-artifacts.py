import gzip
import os
import pathlib
import shutil
import stat
import sys
import tarfile

MAC_METADATA = b"\x00\x05\x16\x07"
LONGEST_PATH = 4096
LARGEST_ENTRY = 8 << 20


class Refused(tarfile.TarError):
    pass


class Room:
    def __init__(self, megabytes, files):
        self.megabytes, self.files = megabytes, files
        self.left, self.files_left = megabytes << 20, files

    def take(self, size):
        self.left -= size
        if self.left < 0:
            raise Refused(f"the artifacts of one run unpack to more than {self.megabytes} MB")

    def take_entry(self):
        self.files_left -= 1
        if self.files_left < 0:
            raise Refused(f"the artifacts of one run hold more than {self.files} files and folders")

    def reconcile(self, before, opened, packed):
        left, files_left = before
        folders = [packed.parent]
        try:
            opened.lstat()
        except FileNotFoundError:
            pass
        else:
            folders.append(opened)
        seen = set()
        while folders:
            for path in folders.pop().iterdir():
                if path == packed:
                    continue
                info = path.lstat()
                files_left -= 1
                if stat.S_ISDIR(info.st_mode):
                    folders.append(path)
                elif stat.S_ISREG(info.st_mode):
                    if info.st_nlink > 1:
                        key = info.st_dev, info.st_ino
                        if key in seen:
                            continue
                        seen.add(key)
                    left -= info.st_size
        self.left, self.files_left = left, files_left


class Unzipped(gzip.GzipFile):
    entries_left = 0
    entry_left = None

    def read(self, size=-1):
        if self.entry_left is not None:
            if not 0 <= size <= min(self.entries_left, self.entry_left):
                raise Refused("its list of files is too large")
            self.entries_left -= size
            self.entry_left -= size
        return super().read(size)


class Archive(tarfile.TarFile):
    room = None

    def next(self):
        self.fileobj.entry_left = LARGEST_ENTRY
        try:
            member = super().next()
        finally:
            self.fileobj.entry_left = None
        if self.pax_headers:
            raise Refused("it sets something for every entry, which tar never does")
        return member

    def _extract_one(self, tarinfo, path, *args, **kwargs):
        destination = pathlib.Path(path, tarinfo.name)
        target = destination
        while not os.path.lexists(target):
            self.room.take_entry()
            target = target.parent
        super()._extract_one(tarinfo, path, *args, **kwargs)
        if (tarinfo.issym() or tarinfo.islnk()) and not os.path.lexists(destination):
            self.room.files_left += 1

    def makefile(self, tarinfo, targetpath):
        if os.path.islink(targetpath) and not os.path.exists(targetpath):
            self.room.take_entry()
        self.room.take(tarinfo.size)
        super().makefile(tarinfo, targetpath)


def checked(member, into):
    if len(member.name) > LONGEST_PATH:
        raise Refused(f"a path in it is longer than {LONGEST_PATH} characters")
    if member.size < 0:
        raise Refused(f"{member.name!r} has a negative size")
    pieces = member.sparse or ()
    if any(min(start, size) < 0 or start + size > member.size for start, size in pieces) or sum(size for _, size in pieces) > member.size:
        raise Refused(f"{member.name!r} holds more than its size says")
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


def remove(path):
    if path.is_dir() and not path.is_symlink():
        shutil.rmtree(path)
    else:
        path.unlink(missing_ok=True)


def unpack(packed, name, room):
    folder = packed.parent
    if any(entry != packed for entry in folder.iterdir()):
        return f"{name} already has its files"
    before = room.left, room.files_left
    opened = folder.with_name(f".{folder.name}")

    def undo():
        for entry in (opened, *folder.iterdir()):
            if entry != packed:
                remove(entry)
        room.left, room.files_left = before

    remove(opened)
    opened.mkdir()
    try:
        with Unzipped(packed) as unzipped:
            unzipped.entries_left = room.files << 10
            with Archive(fileobj=unzipped) as archive:
                archive.room = room
                archive.extractall(opened, filter=checked)
        drop_mac_metadata(opened)
        if os.path.lexists(opened / packed.name):
            undo()
            return f"::warning::{name} holds its own {packed.name}, so it stays packed: unpack it into another folder"
        for entry in sorted(opened.iterdir()):
            entry.rename(folder / entry.name)
        opened.rmdir()
    except BaseException as problem:
        try:
            undo()
        except (OSError, RecursionError) as left:
            message = f"{problem}; some of its files couldn't be removed: {left}"
            try:
                room.reconcile(before, opened, packed)
            except (OSError, RecursionError) as error:
                message += f"; couldn't count what remains: {error}"
            raise Refused(message) from problem
        raise
    return f"{name} unpacked"


def main(downloads):
    failed = False
    room = Room(int(os.environ["AGENT_UNPACK_LIMIT_MB"]), int(os.environ["AGENT_UNPACK_LIMIT_FILES"]))
    for packed in sorted(pathlib.Path(downloads).glob("*/agent-check-*/artifact.tgz")):
        name = packed.parent.relative_to(downloads).as_posix()
        try:
            print(unpack(packed, name, room))
        except Exception as problem:
            failed = True
            print(f"::error::couldn't unpack {name}: {str(problem) or type(problem).__name__}")
    return failed


sys.exit(main(sys.argv[1]))
