#!/usr/bin/env python3
"""Prepare docs/ for mdBook, and check the repository's Markdown links.

    python .github/scripts/prepare-book.py            # check links, then write target/book-src/
    python .github/scripts/prepare-book.py --check    # check links only

Every relative link in every tracked Markdown file must lead to a file or folder that exists; a broken one fails the
run. In the copy made for the book, links that leave the book (files outside docs/, pages not in SUMMARY.md,
folders) are pointed at GitHub, and links to a folder's README.md are pointed at the index.html mdBook makes of it.
Standard library only, so it runs anywhere Python 3.8+ does.
"""

from __future__ import annotations

import posixpath
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
DOCS = "docs"
OUT = ROOT / "target" / "book-src"
REPO_URL = "https://github.com/floaty-bone/command-and-control"
BRANCH = "master"

# [text](target) and ![alt](target), with an optional "title"; <angle-bracketed> targets may hold spaces.
LINK = re.compile(r"(!?\[(?:[^\[\]]|\[[^\]]*\])*\]\()\s*(<[^>]+>|[^)\s]+)((?:\s+\"[^\"]*\")?\s*\))")
FENCE = re.compile(r"^\s*(```|~~~)")
EXTERNAL = re.compile(r"^[a-zA-Z][a-zA-Z0-9+.-]*:")  # http:, https:, mailto:, ...


def tracked_markdown() -> list[str]:
    out = subprocess.run(["git", "ls-files", "--cached", "--others", "--exclude-standard", "*.md"], cwd=ROOT, capture_output=True, text=True, check=True).stdout
    skip = ("node_modules/", "/vendor/", "/.tools/", "template.md")  # templates hold placeholder links on purpose
    return [p for p in out.splitlines() if not any(s in p for s in skip)]


def summary_pages() -> set[str]:
    text = (ROOT / DOCS / "SUMMARY.md").read_text(encoding="utf-8")
    return {posixpath.normpath(posixpath.join(DOCS, m.group(2))) for m in LINK.finditer(text)}


def each_link(text: str):
    """Yields (match, target) for every link outside fenced code blocks and inline code."""
    fenced = False
    offset = 0
    for line in text.splitlines(keepends=True):
        if FENCE.match(line):
            fenced = not fenced
        elif not fenced:
            code = [(m.start(), m.end()) for m in re.finditer(r"`[^`]*`", line)]
            for m in LINK.finditer(line):
                if any(a <= m.start() < b for a, b in code):
                    continue
                yield offset, m
        offset += len(line)


def resolve(src: str, target: str) -> tuple[str, str] | None:
    """The repository path a relative link leads to, and its #anchor; None for links that aren't relative paths."""
    target = target.strip("<>")
    if not target or target.startswith("#") or EXTERNAL.match(target) or target.startswith("/"):
        return None
    path, _, anchor = target.partition("#")
    path = path.split("?")[0]
    from urllib.parse import unquote

    return posixpath.normpath(posixpath.join(posixpath.dirname(src), unquote(path))), anchor


def check() -> int:
    broken = []
    for src in tracked_markdown():
        text = (ROOT / src).read_text(encoding="utf-8")
        for _, m in each_link(text):
            r = resolve(src, m.group(2))
            if r and not (ROOT / r[0]).exists():
                broken.append(f"{src}: {m.group(2)}")
    for b in broken:
        print(f"broken link  {b}", file=sys.stderr)
    print(f"links checked: {len(broken)} broken", file=sys.stderr)
    return 1 if broken else 0


def rewrite(src: str, text: str, pages: set[str]) -> str:
    parts, last = [], 0
    for offset, m in each_link(text):
        r = resolve(src, m.group(2))
        if not r:
            continue
        path, anchor = r
        hash_ = f"#{anchor}" if anchor else ""
        full = ROOT / path
        in_book = path.startswith(DOCS + "/") and (not path.endswith(".md") or path in pages) and full.is_file()
        if in_book and posixpath.basename(path) == "README.md":
            new = posixpath.relpath(posixpath.join(posixpath.dirname(path), "index.md"), posixpath.dirname(src)) + hash_
        elif in_book:
            continue
        else:
            kind = "tree" if full.is_dir() else "blob"
            new = f"{REPO_URL}/{kind}/{BRANCH}/{path}{hash_}"
        start = offset + m.start(2)
        parts.append(text[last:start])
        parts.append(new)
        last = offset + m.end(2)
    parts.append(text[last:])
    return "".join(parts)


def build() -> None:
    if OUT.exists():
        shutil.rmtree(OUT)
    shutil.copytree(ROOT / DOCS, OUT)
    pages = summary_pages()
    for page in sorted(pages):
        src_rel = posixpath.relpath(page, DOCS)
        dest = OUT / src_rel
        text = (ROOT / page).read_text(encoding="utf-8")
        dest.write_text(rewrite(page, text, pages), encoding="utf-8", newline="\n")
    print(f"book source written to {OUT.relative_to(ROOT)} ({len(pages)} pages)", file=sys.stderr)


def main() -> int:
    missing = [p for p in summary_pages() if not (ROOT / p).is_file()]
    for p in missing:
        print(f"SUMMARY.md lists a page that doesn't exist: {p}", file=sys.stderr)
    status = check() or (1 if missing else 0)
    if status or "--check" in sys.argv[1:]:
        return status
    build()
    return 0


if __name__ == "__main__":
    sys.exit(main())
