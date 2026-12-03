"""House rule guard (15-10 AC-4): a native <select> never ships on the hub page.

The kit's rule: a native select draws its own chevron against the control edge and cannot match the
system, so the listbox pattern (components/forms-advanced.md) replaces it.

Usage: python scripts/lint_native_select.py [file ...]   (default: hub/hub.html)
Exit 0 = no native select element; exit 1 = at least one, with line numbers.
"""
import re
import sys

DEFAULT = ["hub/hub.html"]
TAG = re.compile(r"<select\b", re.IGNORECASE)


def scan(path):
    hits = []
    with open(path, encoding="utf-8") as f:
        for n, line in enumerate(f, 1):
            if TAG.search(line):
                hits.append((n, line.strip()[:120]))
    return hits


def main(argv):
    files = argv or DEFAULT
    bad = 0
    for path in files:
        for n, text in scan(path):
            print(f"FAIL {path}:{n}: native <select> (use the listbox): {text}")
            bad += 1
    if bad:
        print(f"lint_native_select: {bad} native select element(s)")
        return 1
    print(f"lint_native_select: ok ({', '.join(files)})")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
