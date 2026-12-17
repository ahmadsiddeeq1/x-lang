"""Writes x/src/tz.txt: each IANA time zone with its current rule as a POSIX TZ string,
plus the zone's explicit changes since 2015 when it has any.

The rules come from compiled tzdata (TZif files), whose last line is that string.
A line is `Name RULE` or `Name RULE|t:off,t:off,...`, where t is the change's UTC time in
minutes since 1970, base 36, and off the offset after it in minutes east of UTC. The rule
applies after the last change (and, as an approximation, before the first).
Usage: python tools/gen_tz.py [zoneinfo folder]
Default folder: /usr/share/zoneinfo, or msys64's copy on Windows.
"""
import os
import struct
import sys

SINCE = 1420070400  # 2015-01-01 UTC

SKIP_DIRS = {"posix", "right"}
SKIP_FILES = {"posixrules", "Factory", "localtime", "leapseconds", "leap-seconds.list", "SECURITY", "tzdata.zi"}


def footer(path):
    with open(path, "rb") as f:
        data = f.read()
    if not data.startswith(b"TZif"):
        return None
    lines = data.rstrip(b"\n").rsplit(b"\n", 1)
    if len(lines) < 2:
        return None
    rule = lines[1].decode("ascii", "replace").strip()
    return rule or None


def changes(path):
    """The TZif v2 transitions since SINCE, as (utc seconds, offset seconds)."""
    with open(path, "rb") as f:
        d = f.read()
    if not d.startswith(b"TZif") or d[4:5] < b"2":
        return []

    def counts(o):
        return struct.unpack(">6l", d[o + 20:o + 44])

    isut, isstd, leap, timecnt, typecnt, charcnt = counts(0)
    o = 44 + timecnt * 4 + timecnt + typecnt * 6 + charcnt + leap * 8 + isstd + isut
    isut, isstd, leap, timecnt, typecnt, charcnt = counts(o)
    o += 44
    times = struct.unpack(f">{timecnt}q", d[o:o + timecnt * 8])
    o += timecnt * 8
    idx = d[o:o + timecnt]
    o += timecnt
    types = [struct.unpack(">lBB", d[o + i * 6:o + i * 6 + 6]) for i in range(typecnt)]
    return [(t, types[i][0]) for t, i in zip(times, idx) if t >= SINCE]


def b36(n):
    digits = "0123456789abcdefghijklmnopqrstuvwxyz"
    out = ""
    while True:
        n, r = divmod(n, 36)
        out = digits[r] + out
        if n == 0:
            return out


def main():
    root = sys.argv[1] if len(sys.argv) > 1 else None
    if root is None:
        for c in ("/usr/share/zoneinfo", "C:/msys64/usr/share/zoneinfo"):
            if os.path.isdir(c):
                root = c
                break
    if root is None or not os.path.isdir(root):
        sys.exit("no zoneinfo folder found; pass one")
    version = "unknown"
    zi = os.path.join(root, "tzdata.zi")
    if os.path.exists(zi):
        with open(zi, encoding="utf-8", errors="replace") as f:
            first = f.readline().strip()
        if first.startswith("# version"):
            version = first.split()[-1].replace("-dirty", "")
    rows = []
    for dirpath, dirnames, filenames in os.walk(root):
        rel_dir = os.path.relpath(dirpath, root).replace("\\", "/")
        dirnames[:] = [d for d in dirnames if not (rel_dir == "." and d in SKIP_DIRS)]
        for fn in filenames:
            if fn in SKIP_FILES or fn.endswith(".tab"):
                continue
            name = fn if rel_dir == "." else rel_dir + "/" + fn
            path = os.path.join(dirpath, fn)
            rule = footer(path)
            if rule:
                ch = changes(path)
                if ch:
                    rule += "|" + ",".join(f"{b36(t // 60)}:{off // 60}" for t, off in ch)
                rows.append((name, rule))
    rows.sort()
    out = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "src", "tz.txt")
    with open(out, "w", encoding="ascii", newline="\n") as f:
        f.write(f"# tzdata {version}: zone and its current rule (POSIX TZ). Made by tools/gen_tz.py.\n")
        for name, rule in rows:
            f.write(f"{name} {rule}\n")
    print(f"{len(rows)} zones from tzdata {version} -> {os.path.normpath(out)}")


if __name__ == "__main__":
    main()
