#!/usr/bin/env python3
"""Validate local Markdown links, code fences, and generated diagram references."""
from __future__ import annotations

import argparse
from pathlib import Path
import re
from urllib.parse import unquote, urlsplit

from draw_diagrams import ROOT, diagrams, render


def inspect_page(page: Path) -> tuple[set[Path], list[str]]:
    """Check prose links without treating code examples as file references."""
    figures, errors = set(), []
    fence, opened_at = '', 0
    for line_number, line in enumerate(page.read_text().splitlines(), 1):
        match = re.match(r'^\s*(`{3,}|~{3,})(.*)$', line)
        if match:
            marker, suffix = match.groups()
            if not fence:
                fence, opened_at = marker, line_number
            elif marker[0] == fence[0] and len(marker) >= len(fence) and not suffix.strip():
                fence = ''
            continue
        if fence:
            continue
        prose = re.sub(r'`[^`]*`', '', line)
        for target in re.findall(r'\]\(([^)]+)\)', prose):
            url = urlsplit(target.strip().strip('<>'))
            if url.scheme or url.netloc or not url.path:
                continue
            local_path = unquote(url.path)
            if local_path.startswith('/'):
                path = (ROOT / local_path.lstrip('/')).resolve()
            else:
                path = (page.parent / local_path).resolve()
            if not path.exists():
                errors.append(f'{page.relative_to(ROOT)}:{line_number}: missing {target}')
            if path.parent == ROOT/'docs/diagrams' and path.suffix == '.svg':
                figures.add(path)
    if fence:
        errors.append(f'{page.relative_to(ROOT)}:{opened_at}: unclosed code fence')
    return figures, errors


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--render', action='store_true', help='Regenerate fixed-layout SVGs first')
    args = parser.parse_args()
    if args.render:
        render()
    pages = sorted((ROOT/'docs').rglob('*.md')) + [ROOT/'README.md']
    figures, errors = set(), []
    for page in pages:
        found, invalid = inspect_page(page)
        figures.update(found)
        errors.extend(invalid)
    for figure in diagrams():
        path = ROOT/'docs/diagrams'/f'{figure.name}.svg'
        if path not in figures:
            errors.append(f'Diagram is not linked: {path.relative_to(ROOT)}')
        elif path.exists() and path.read_text() != figure.svg:
            errors.append(f'Stale SVG: {path.relative_to(ROOT)}; rebuild the documentation')
    if errors:
        print('\n'.join(errors))
        return 1
    print(f'Checked {len(pages)} Markdown files and {len(figures)} SVG diagrams.')
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
