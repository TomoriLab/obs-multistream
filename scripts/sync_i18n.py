#!/usr/bin/env python3
"""Mirror PO files after a Rust or Qt module moves. No network or package dependencies."""

import argparse
from collections import defaultdict
import json
from pathlib import Path
import re
import sys

LANGUAGES = {"en": "en", "ko": "ko", "jp": "ja"}
CALL = re.compile(r'\b(?:tr|trf|tr_cstr|translated|oms_tr)\s*\(\s*"([a-zA-Z0-9_.-]+)"')
PARAM = re.compile(r"\{[a-zA-Z0-9_]+\}|%[1-9][0-9]*")


def sources(root):
    owners = {}
    for path in sorted((root / "crates").rglob("*")):
        if path.suffix not in {".rs", ".cpp"} or not path.is_file():
            continue
        for key in CALL.findall(path.read_text(encoding="utf-8")):
            # The first call owns a shared key. A file move never duplicates the translation.
            owners.setdefault(key, path.relative_to(root).with_suffix(".po"))
    if not owners:
        raise ValueError("no translation calls found")
    return owners


def parse_block(block):
    values = {}
    current = None
    for raw in block.splitlines():
        line = raw.strip()
        if not line or line.startswith("#"):
            if line.startswith("#,") and "fuzzy" in line:
                raise ValueError("unreviewed translation")
            continue
        if not line.startswith('"'):
            current, _, line = line.partition(" ")
            if current not in {"msgid", "msgstr"} or current in values:
                raise ValueError("expected one msgid/msgstr pair per block")
            values[current] = ""
        if current is None:
            raise ValueError("unexpected continuation")
        values[current] += json.loads(line)
    if set(values) != {"msgid", "msgstr"}:
        raise ValueError("incomplete PO entry")
    return values["msgid"], values["msgstr"]


def inventory(folder, language):
    header = None
    records = {}
    files = set()
    for path in sorted(folder.rglob("*.po")):
        if not path.resolve().is_relative_to(folder.resolve()) or path.is_symlink():
            raise ValueError(f"catalog outside language root: {path}")
        files.add(path)
        blocks = re.split(r"\n[ \t]*\n+", path.read_text(encoding="utf-8").strip())
        for block in blocks:
            key, text = parse_block(block)
            if not key:
                if f"Language: {language}\n" not in text or "charset=UTF-8" not in text:
                    raise ValueError(f"invalid locale header in {path}")
                header = header or block
            elif key in records:
                raise ValueError(f"duplicate key {key} in {path}")
            else:
                records[key] = (path, block, text)
    if not header:
        raise ValueError(f"missing PO header in {folder}")
    return header, records, files


def synchronize(root, write):
    owners = sources(root)
    updates = {}
    obsolete = set()
    problems = []
    parameters = {}
    for tag, language in LANGUAGES.items():
        folder = root / "i18n" / tag
        header, records, files = inventory(folder, language)
        orphaned = set(records) - set(owners)
        if orphaned:
            raise ValueError(f"unused messages in {tag}, review before removing: {sorted(orphaned)}")
        grouped = defaultdict(list)
        for key, relative in sorted(owners.items()):
            path = folder / relative
            current, block, text = records.get(key, (None, f'msgid "{key}"\nmsgstr ""', ""))
            if not text.strip():
                problems.append(f"{tag}: translation required for {key}")
            if not write and path != current:
                problems.append(f"{tag}: {key} must be in {relative}")
            names = sorted(PARAM.findall(text))
            if parameters.setdefault(key, names) != names and text:
                problems.append(f"{tag}: inconsistent placeholders for {key}")
            grouped[path].append(block)
        for path, blocks in grouped.items():
            if not path.resolve().is_relative_to(folder.resolve()):
                raise ValueError(f"output outside language root: {path}")
            updates[path] = "\n\n".join([header, *blocks]) + "\n"
        obsolete.update(files - set(grouped))
    if write:
        # Validate all languages before replacing any file. Remove only fully relocated catalogs.
        for path, data in updates.items():
            path.parent.mkdir(parents=True, exist_ok=True)
            if not path.exists() or path.read_text(encoding="utf-8") != data:
                path.write_text(data, encoding="utf-8", newline="\n")
        for path in obsolete:
            path.unlink()
    elif obsolete:
        problems.extend(f"obsolete catalog {path}" for path in sorted(obsolete))
    if problems:
        raise ValueError("\n".join(problems))
    print(f"{len(owners)} messages per language, {len(updates)} PO files, {len(LANGUAGES)} languages")


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[1])
    mode = cli.add_mutually_exclusive_group()
    mode.add_argument("--sync", action="store_true")
    mode.add_argument("--check", action="store_true")
    args = cli.parse_args()
    try:
        synchronize(args.root.resolve(), args.sync)
    except (OSError, ValueError) as error:
        print(error, file=sys.stderr)
        sys.exit(1)
