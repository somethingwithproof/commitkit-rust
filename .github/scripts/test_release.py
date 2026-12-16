# SPDX-FileCopyrightText: 2026 Thomas Vincent <thomasvincent@gmail.com>
# SPDX-License-Identifier: MIT

import json
import subprocess
import tempfile
import unittest
from contextlib import chdir
from unittest.mock import patch

import release


class ReleaseTests(unittest.TestCase):
    def setUp(self):
        self.enterContext(chdir(self.enterContext(tempfile.TemporaryDirectory())))
        package = 'name = "commitkit"\nversion = "0.1.0"\n'
        release.MANIFEST.write_text("[package]\n" + package)
        self.dependency = '[[package]]\nname = "other"\nversion = "0.1.0"\n'
        release.LOCK.write_text("[[package]]\n" + package + self.dependency)
        self.history = "## 1.0.0 (2026-07-20)\n\n- Historical entry\n"
        release.CHANGELOG.write_text("# Changelog\n\n## Unreleased\n\n- Current change\n\n" + self.history)

    def test_reconcile_initial_versions_preserving_dependencies_and_history(self):
        self.assertEqual(release.prepare("1.0.0", "minor"), "1.1.0")
        self.assertEqual(release.package_version(), "1.1.0")
        self.assertIn(self.dependency, release.LOCK.read_text())
        self.assertTrue(release.CHANGELOG.read_text().endswith(self.history))
        self.assertEqual(release.verify("1.0.0", "1.1.0"), "- Current change")

    @patch("subprocess.run")
    @patch("subprocess.check_output", return_value="v1.9.9\nv1.10.2\nv2.0.0-rc.1\n")
    def test_stable_tags_sort_numerically(self, tags, ancestor):
        self.assertEqual(release.latest_version(), "1.10.2")
        self.assertEqual(
            release.bumps("1.10.2"),
            {"major": "2.0.0", "minor": "1.11.0", "patch": "1.10.3"},
        )
        ancestor.assert_called_once_with(
            ["git", "merge-base", "--is-ancestor", "refs/tags/v1.10.2", "HEAD"],
            check=True,
        )

    def test_reject_unpublished_and_previously_released_versions(self):
        release.prepare("1.0.0", "patch")
        with self.assertRaises(ValueError):
            release.prepare("1.0.0", "major")
        with self.assertRaises(ValueError):
            release.verify("1.0.1", "1.0.1")
        for wrong in ("1.0.2", "v1.0.1", "01.0.1", "1.0.1-rc.1"):
            with self.subTest(wrong=wrong), self.assertRaises(ValueError):
                release.verify("1.0.0", wrong)

    @patch("release.latest_version", return_value="1.1.0")
    @patch("subprocess.check_output")
    def test_only_a_published_stable_release_completes_the_tag(self, api, latest):
        published = {
            "tag_name": "v1.1.0",
            "published_at": "2026-12-15T12:00:00Z",
            "draft": False,
            "prerelease": False,
        }
        api.return_value = json.dumps(published)
        release.check_published()
        api.assert_called_once_with(["gh", "api", "repos/{owner}/{repo}/releases/tags/v1.1.0"], text=True)
        for change in (
            {"draft": True},
            {"prerelease": True},
            {"tag_name": "v1.0.0"},
            {"published_at": None},
            {"published_at": " "},
            {"published_at": True},
        ):
            api.return_value = json.dumps(published | change)
            with self.subTest(change=change), self.assertRaisesRegex(ValueError, "v1.1.0"):
                release.check_published()
        api.side_effect = subprocess.CalledProcessError(1, "gh api")
        with self.assertRaisesRegex(ValueError, "v1.1.0"):
            release.check_published()

    def test_reject_stale_missing_and_duplicate_root_lock_entries(self):
        release.prepare("1.0.0", "major")
        lock = release.LOCK.read_text()
        for invalid in (lock.replace("2.0.0", "0.1.0"), self.dependency, lock + lock):
            release.LOCK.write_text(invalid)
            with self.subTest(invalid=invalid), self.assertRaisesRegex(ValueError, "Cargo.lock"):
                release.verify("1.0.0", "2.0.0")

    def test_reject_missing_notes_or_wrong_version(self):
        release.prepare("1.0.0", "patch")
        log = release.CHANGELOG.read_text()
        for invalid in (
            self.history,
            log.replace("1.0.1", "1.0.2"),
            log.replace("- Current change", ""),
        ):
            release.CHANGELOG.write_text(invalid)
            with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                release.verify("1.0.0", "1.0.1")

    @patch("subprocess.check_output", return_value="- Fix the regression\n")
    def test_subsequent_release_uses_commits_when_unreleased_is_empty(self, log):
        release.prepare("1.0.0", "minor")
        release.prepare("1.1.0", "patch")
        self.assertEqual(release.verify("1.1.0", "1.1.1"), "- Fix the regression")
        log.assert_called_once_with(["git", "log", "--format=- %s", "refs/tags/v1.1.0..HEAD"], text=True)
