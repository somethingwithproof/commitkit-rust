# SPDX-FileCopyrightText: 2026 Thomas Vincent <thomasvincent@gmail.com>
# SPDX-License-Identifier: MIT
"""Prepare and check CommitKit release metadata without publishing anything."""

import argparse
import json
import re
import subprocess
import tomllib
from datetime import UTC, datetime
from pathlib import Path

MANIFEST = Path("Cargo.toml")
LOCK = Path("Cargo.lock")
CHANGELOG = Path("CHANGELOG.md")
VERSION = re.compile(r"(?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]*)){2}")


def latest_version() -> str:
    tags = subprocess.check_output(["git", "tag", "--list", "v*"], text=True)
    versions = [tag[1:] for tag in tags.splitlines() if VERSION.fullmatch(tag[1:])]
    if not versions:
        raise ValueError("No stable release tag. Fetch the full tag history.")
    latest = max(versions, key=lambda v: tuple(map(int, v.split("."))))
    subprocess.run(
        ["git", "merge-base", "--is-ancestor", f"refs/tags/v{latest}", "HEAD"],
        check=True,
    )
    return latest


def check_published() -> None:
    # A failed publication can leave the tag reserved without a release.
    tag = f"v{latest_version()}"
    try:
        data = json.loads(
            subprocess.check_output(["gh", "api", f"repos/{{owner}}/{{repo}}/releases/tags/{tag}"], text=True)
        )
    except subprocess.CalledProcessError as error:
        raise ValueError(f"Could not confirm the GitHub release for {tag}") from error
    if (
        not isinstance(data, dict)
        or data.get("tag_name") != tag
        or data.get("draft") is not False
        or data.get("prerelease") is not False
        or not isinstance(data.get("published_at"), str)
        or not data["published_at"].strip()
    ):
        raise ValueError(f"Complete the stable GitHub release for {tag} before advancing")


def bumps(previous: str) -> dict[str, str]:
    major, minor, patch = map(int, previous.split("."))
    return {
        "major": f"{major + 1}.0.0",
        "minor": f"{major}.{minor + 1}.0",
        "patch": f"{major}.{minor}.{patch + 1}",
    }


def package_version() -> str:
    package = tomllib.loads(MANIFEST.read_text())["package"]
    locked = [
        p["version"]
        for p in tomllib.loads(LOCK.read_text())["package"]
        if p["name"] == "commitkit" and "source" not in p
    ]
    version = package["version"]
    if package["name"] != "commitkit" or not VERSION.fullmatch(version):
        raise ValueError("Expected a stable commitkit package version")
    if locked != [version]:
        raise ValueError("Cargo.lock must contain one matching local commitkit package")
    return version


def prepare(previous: str, bump: str) -> str:
    current = package_version()
    # The historical v1.0.0 release still declared 0.1.0 in both Cargo files.
    if current != previous and (previous, current) != ("1.0.0", "0.1.0"):
        raise ValueError("Resolve the difference between Cargo and the latest tag first")
    version = bumps(previous)[bump]
    log = CHANGELOG.read_text()
    if log.count("\n## Unreleased\n") != 1 or f"\n## {version} " in log:
        raise ValueError("Expected one Unreleased section and no existing release entry")
    start, pending = log.split("\n## Unreleased\n")
    notes, history = pending.split("\n## ", 1)
    if not notes.strip():
        notes = subprocess.check_output(["git", "log", "--format=- %s", f"refs/tags/v{previous}..HEAD"], text=True)
    if not notes.strip():
        raise ValueError("No release notes found")
    date = datetime.now(UTC).date()
    for path in (MANIFEST, LOCK):
        text = path.read_text()
        old = f'name = "commitkit"\nversion = "{current}"'
        if text.count(old) != 1:
            raise ValueError(f"Cannot identify a unique commitkit version in {path}")
        path.write_text(text.replace(old, f'name = "commitkit"\nversion = "{version}"'))
    CHANGELOG.write_text(f"{start}\n## Unreleased\n\n## {version} ({date})\n\n{notes.strip()}\n\n## {history}")
    verify(previous, version)
    return version


def verify(previous: str, version: str) -> str:
    if version != package_version() or version not in bumps(previous).values():
        raise ValueError(f"Expected one SemVer bump from v{previous} matching Cargo")
    headings = re.split(r"^## ", CHANGELOG.read_text(), flags=re.MULTILINE)
    if len(headings) < 3 or headings[1].strip() != "Unreleased":
        raise ValueError("Expected an empty Unreleased section above the release")
    heading, _, notes = headings[2].partition("\n")
    expected = re.escape(version) + r" \([0-9]{4}-[0-9]{2}-[0-9]{2}\)"
    if not re.fullmatch(expected, heading) or not notes.strip():
        raise ValueError("Expected a dated changelog entry with notes after Unreleased")
    return notes.strip()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("version")
    commands.add_parser("check-published")
    commands.add_parser("prepare").add_argument("bump", choices=("major", "minor", "patch"))
    commands.add_parser("verify").add_argument("version")
    args = parser.parse_args()
    try:
        if args.command == "version":
            print(package_version())
        elif args.command == "check-published":
            check_published()
        elif args.command == "prepare":
            print(prepare(latest_version(), args.bump))
        else:
            print(verify(latest_version(), args.version))
    except ValueError as error:
        parser.error(str(error))
