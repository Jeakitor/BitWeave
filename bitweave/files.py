"""Read folders from the disk and restore them safely, for format version 3.

Restoring writes only below a new, empty folder. folder.decompress() already refused names that
could leave it; names that are special on Windows are refused here.
"""

import os
import stat
from datetime import datetime, timedelta
from pathlib import PurePath

from bitweave.archive import MAX_ORIGINAL, SizeLimitError
from bitweave.folder import EMPTY_FOLDER, EXECUTABLE, FILE, Entry

WINDOWS_DEVICES = {"CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$",
                   *(port + n for port in ("COM", "LPT") for n in "123456789\u00b9\u00b2\u00b3")}


def printable(name):
    """Show characters that could confuse or control a terminal as \\u{...}."""
    def hidden(c):
        n = ord(c)
        return n < 32 or 127 <= n < 160 or n in (0x061C, 0x200E, 0x200F, 0x2028, 0x2029) or \
            0x202A <= n <= 0x202E or 0x2066 <= n <= 0x2069
    return "".join(f"\\u{{{ord(c):x}}}" if hidden(c) else c for c in name)


def date(nanoseconds):
    """UTC, to the second."""
    return str(datetime(1970, 1, 1) + timedelta(seconds=nanoseconds // 10**9))


# ---------- reading ----------

def is_link(info):
    # the second part finds Windows junctions, but not files that OneDrive keeps online
    return stat.S_ISLNK(info.st_mode) or bool(getattr(info, "st_reparse_tag", 0) & 0x20000000)


def check_own_name(name, path):
    """Stop at names that could not be restored here, or that Windows would open as another file."""
    try:
        name.encode()
    except UnicodeEncodeError:
        raise OSError(f"name is not valid Unicode: {path}") from None
    problem = windows_problem(name) if os.name == "nt" and name else None
    if problem:
        raise OSError(f"cannot store {path}: {problem}")


def read_folders(inputs, skip_links):
    """Return (entries, number of links left out).

    One folder is stored without its own name, several inputs each under their last name.
    Links are followed only if they are inputs themselves."""
    todo = []
    for path in inputs:
        name = "" if len(inputs) == 1 else PurePath(path).name
        if len(inputs) > 1 and name in ("", ".."):
            raise OSError(f"input has no name of its own: {path}")
        if name and any(os.path.normcase(name) == os.path.normcase(n) for n, _, _ in todo):
            raise OSError(f"two inputs have the same name: {name}")
        check_own_name(name, path)
        todo.append((name, path, os.stat(path)))  # follows a link
    entries, skipped, total = [], 0, 0
    while todo:
        name, path, info = todo.pop()
        modified = max(-2**63, min(info.st_mtime_ns, 2**63 - 1))
        if is_link(info):
            if not skip_links:
                raise OSError(f"found a link (use --skip-links to leave links out): {path}")
            skipped += 1
        elif stat.S_ISDIR(info.st_mode):
            children = []
            for child in os.listdir(path):
                child_path = os.path.join(path, child)
                check_own_name(child, child_path)
                child_info = os.lstat(child_path)
                children.append((f"{name}/{child}" if name else child, child_path, child_info))
            todo += children
            if name and all(skip_links and is_link(info) for _, _, info in children):
                entries.append(Entry(name, EMPTY_FOLDER, modified))
        elif stat.S_ISREG(info.st_mode):
            total += info.st_size
            if total > MAX_ORIGINAL:
                raise SizeLimitError(f"the files exceed the {MAX_ORIGINAL}-byte limit in total")
            with open(path, "rb") as f:
                data = f.read()
            executable = os.name != "nt" and info.st_mode & stat.S_IXUSR
            entries.append(Entry(name, EXECUTABLE if executable else FILE, modified, data))
        else:
            raise OSError(f"neither a file nor a folder: {path}")
    return entries, skipped


# ---------- restoring ----------

def windows_problem(name):
    """Return why Windows cannot store this name or treats it specially, or None."""
    for part in name.split("/"):
        for c in part:
            if ord(c) < 32 or c in '\\:*?"<>|':
                return f"the character {printable(c)} is not allowed"
        if part[-1] in ". ":
            return "a name cannot end with a dot or a space"
        if part.split(".")[0].rstrip(" ").upper() in WINDOWS_DEVICES:
            return f"{part} is the name of a device"
    return None


def check_names(entries):
    """Refuse the whole archive before anything is written."""
    for entry in entries:
        problem = windows_problem(entry.name) if os.name == "nt" else None
        if problem:
            raise OSError(f"cannot restore {printable(entry.name)} on Windows: {problem}")


def restore(entries, target):
    """Write the entries, in the order of the archive, into the new folder `target`."""
    known = []  # the folders of the entry before; everything in a folder comes in one piece
    for entry in entries:
        parts = entry.name.split("/")
        folders = parts if entry.kind == EMPTY_FOLDER else parts[:-1]
        same = 0
        while same < min(len(folders), len(known)) and folders[same] == known[same]:
            same += 1
        known = folders
        path = os.path.join(target, *parts)
        try:
            for depth in range(same, len(folders)):
                os.mkdir(os.path.join(target, *folders[:depth + 1]))
            if entry.kind == EMPTY_FOLDER:
                continue
            mode = 0o777 if entry.kind == EXECUTABLE else 0o666  # minus the umask
            flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL | getattr(os, "O_BINARY", 0)
            with open(os.open(path, flags, mode), "wb") as f:
                f.write(entry.data)
        except (FileExistsError, PermissionError) as e:
            if isinstance(e, PermissionError) and not os.path.lexists(path):
                raise
            # the folder was empty, so the archive itself has both; Windows says "permission
            # denied" where a folder has the name of the new file
            raise OSError(f"cannot restore {printable(entry.name)}: this system does not "
                          "distinguish it from another name in the archive") from None
        set_date(path, entry)


def set_date(path, entry):
    try:
        os.utime(path, ns=(entry.modified, entry.modified))
    except OSError:
        pass  # not every disk can store every date, and the content matters more


def make_executable(path):
    """For everyone who may read the file."""
    if os.name != "nt":
        mode = stat.S_IMODE(os.stat(path).st_mode)
        os.chmod(path, mode | (mode & 0o444) >> 2)
