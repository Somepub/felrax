#!/usr/bin/env python3
"""Convert GitHub's repository-root diagram paths to local book paths."""

import json
import posixpath
import re
import sys


def rewrite(items):
    for item in items:
        chapter = item.get("Chapter")
        if chapter is None:
            continue
        directory = posixpath.dirname(chapter["path"] or "")
        diagram_dir = posixpath.relpath("diagrams", directory or ".")
        chapter["content"] = re.sub(
            r"(!\[[^\]\n]*\]\()/docs/diagrams/",
            lambda match: match[1] + diagram_dir + "/",
            chapter["content"],
        )
        rewrite(chapter["sub_items"])


if __name__ == "__main__":
    if sys.argv[1:2] == ["supports"]:
        sys.exit(0 if sys.argv[2:] == ["html"] else 1)
    _, book = json.load(sys.stdin)
    rewrite(book["items"] if "items" in book else book["sections"])
    json.dump(book, sys.stdout)
