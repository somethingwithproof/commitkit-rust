// SPDX-FileCopyrightText: 2025-2026 Thomas Vincent <thomasvincent@gmail.com>
// SPDX-License-Identifier: MIT

use anyhow::{Context, Result};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

/// Represents a changelog manager for generating and updating CHANGELOG.md files
pub struct ChangelogManager {
    file_path: PathBuf,
    project_name: String,
    version: Option<String>,
}

impl ChangelogManager {
    /// Creates a new changelog manager
    pub fn new<P: AsRef<Path>>(path: P, project_name: &str) -> Self {
        Self {
            file_path: PathBuf::from(path.as_ref()),
            project_name: project_name.to_string(),
            version: None,
        }
    }

    /// Sets the current version for changelog entries
    pub fn with_version(mut self, version: &str) -> Self {
        self.version = Some(version.to_string());
        self
    }

    /// Adds a new entry to the changelog file
    pub fn add_entry(
        &self,
        commit_type: &str,
        scope: Option<&str>,
        subject: &str,
        body: Option<&str>,
    ) -> Result<()> {
        // Create file if it doesn't exist
        if !self.file_path.exists() {
            self.create_new_changelog()?;
        }

        // Read existing content
        let content =
            fs::read_to_string(&self.file_path).context("Failed to read changelog file")?;

        let mut lines: Vec<String> = content.lines().map(|s| s.to_string()).collect();
        let entry = self.format_entry(commit_type, scope, subject, body);

        // Without a version, entries never go into the section of a finished release
        let section = self.version.as_deref().unwrap_or("Unreleased");
        if let Some(i) = lines.iter().position(|line| is_section(line, section)) {
            lines.splice(i + 1..i + 1, [String::new(), entry]);
        } else {
            let header = match &self.version {
                Some(version) => format!(
                    "## {} ({})",
                    version,
                    chrono::Local::now().format("%Y-%m-%d")
                ),
                None => "## Unreleased".to_string(),
            };
            let i = lines
                .iter()
                .position(|line| line.starts_with("## "))
                .unwrap_or(lines.len());
            lines.splice(i..i, [header, String::new(), entry, String::new()]);
        }

        self.write(&lines)
    }

    fn write(&self, lines: &[String]) -> Result<()> {
        let text = format!("{}\n", lines.join("\n").trim_end());
        fs::write(&self.file_path, text).context("Failed to write changelog file")
    }

    /// Creates a new changelog file with standard header
    fn create_new_changelog(&self) -> Result<()> {
        let header = format!("# Changelog\n\nAll notable changes to {} will be documented in this file.\n\n\
        The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),\n\
        and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).\n\n",
            self.project_name
        );

        let mut file = File::create(&self.file_path).context("Failed to create changelog file")?;

        file.write_all(header.as_bytes())
            .context("Failed to write changelog header")?;

        Ok(())
    }

    /// Formats a changelog entry based on conventional commit format
    fn format_entry(
        &self,
        commit_type: &str,
        scope: Option<&str>,
        subject: &str,
        body: Option<&str>,
    ) -> String {
        let display_type = match commit_type {
            "feat" => "Added",
            "fix" => "Fixed",
            "perf" => "Performance",
            "refactor" => "Changed",
            "docs" => "Documentation",
            "test" => "Tests",
            "build" => "Build",
            "ci" => "CI",
            "chore" => "Maintenance",
            "style" => "Style",
            "revert" => "Reverted",
            _ => commit_type,
        };

        let mut entry = format!("- **{}**", display_type);

        if let Some(scope_value) = scope {
            if !scope_value.is_empty() {
                entry.push_str(&format!(" ({})", scope_value));
            }
        }

        entry.push_str(&format!(": {}", subject));

        if let Some(body_text) = body {
            if !body_text.is_empty() {
                // Add the body as sub-points, indented
                for line in body_text.lines() {
                    if !line.trim().is_empty() {
                        entry.push_str(&format!("\n  - {}", line.trim()));
                    }
                }
            }
        }

        entry
    }

    /// Update version header in changelog
    pub fn update_version(&self, new_version: &str) -> Result<()> {
        if !self.file_path.exists() {
            return Err(anyhow::anyhow!("Changelog file does not exist"));
        }

        let file = File::open(&self.file_path).context("Failed to open changelog file")?;

        let reader = BufReader::new(file);
        let mut lines: Vec<String> = reader
            .lines()
            .collect::<std::io::Result<_>>()
            .context("Failed to read changelog lines")?;

        // Turn the "Unreleased" section into the release, below a new empty one
        let i = lines
            .iter()
            .position(|line| is_section(line, "Unreleased"))
            .context("The changelog has no Unreleased section")?;
        let date = chrono::Local::now().format("%Y-%m-%d");
        let (unreleased, release) = if lines[i].starts_with("## [") {
            ("## [Unreleased]", format!("## [{new_version}] - {date}"))
        } else {
            ("## Unreleased", format!("## {new_version} ({date})"))
        };
        lines.splice(i..=i, [unreleased.to_string(), String::new(), release]);

        self.write(&lines)
    }
}

/// Whether a line is the header of a section, such as `## 1.0.0 (2026-01-31)`
/// or `## [1.0.0] - 2026-01-31`
fn is_section(line: &str, name: &str) -> bool {
    line.trim_start_matches('\u{feff}')
        .strip_prefix("## ")
        .map(|title| title.trim_start_matches([' ', '[', '\\']))
        .and_then(|title| Some((title.get(..name.len())?, &title[name.len()..])))
        .is_some_and(|(title, rest)| {
            title.eq_ignore_ascii_case(name)
                && !rest.starts_with(|c: char| c.is_alphanumeric() || ".-+".contains(c))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Run `change` on a changelog with this text and return the new text
    fn changed(text: &str, change: impl Fn(&ChangelogManager) -> Result<()>) -> String {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("CHANGELOG.md");
        fs::write(&path, text).unwrap();
        change(&ChangelogManager::new(&path, "demo")).unwrap();
        fs::read_to_string(&path).unwrap()
    }

    fn add(changelog: &ChangelogManager) -> Result<()> {
        changelog.add_entry("feat", Some("cli"), "add a flag", Some("Why\n\nHow"))
    }

    const ENTRY: &str = "- **Added** (cli): add a flag\n  - Why\n  - How\n";

    #[test]
    fn creates_the_file_with_an_unreleased_section() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("CHANGELOG.md");
        add(&ChangelogManager::new(&path, "demo")).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("# Changelog\n\nAll notable changes to demo"));
        assert!(
            text.ends_with(&format!("\n\n## Unreleased\n\n{ENTRY}")),
            "{text}"
        );
    }

    #[test]
    fn puts_the_newest_entry_first() {
        for header in [
            "## Unreleased",
            "## [Unreleased]",
            "## Unreleased (2026-01-31)",
            "## \\[Unreleased\\]",
            "## [Unreleased](https://example.com/compare)",
        ] {
            assert_eq!(
                changed(&format!("# Changelog\n\n{header}\n\n- old\n"), add),
                format!("# Changelog\n\n{header}\n\n{ENTRY}\n- old\n")
            );
        }
    }

    #[test]
    fn leaves_released_sections_alone() {
        assert_eq!(
            changed("# Changelog\n\n## [1.0.0] - 2026-01-31\n\n- old\n", add),
            format!("# Changelog\n\n## Unreleased\n\n{ENTRY}\n## [1.0.0] - 2026-01-31\n\n- old\n")
        );
    }

    #[test]
    fn releases_the_unreleased_section_in_its_own_style() {
        let date = chrono::Local::now().format("%Y-%m-%d");
        assert_eq!(
            changed("## [Unreleased]\n\n- new\n", |c| c.update_version("1.1.0")),
            format!("## [Unreleased]\n\n## [1.1.0] - {date}\n\n- new\n")
        );
        assert_eq!(
            changed("## Unreleased\n\n- new\n", |c| c.update_version("1.1.0")),
            format!("## Unreleased\n\n## 1.1.0 ({date})\n\n- new\n")
        );
    }

    #[test]
    fn reports_a_changelog_without_an_unreleased_section() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("CHANGELOG.md");
        let changelog = ChangelogManager::new(&path, "demo");
        assert!(changelog.update_version("1.1.0").is_err());
        fs::write(&path, "## 1.0.0\n").unwrap();
        assert!(changelog.update_version("1.1.0").is_err());
    }
}
