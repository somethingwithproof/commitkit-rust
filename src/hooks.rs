// SPDX-FileCopyrightText: 2025-2026 Thomas Vincent <thomasvincent@gmail.com>
// SPDX-License-Identifier: MIT

use anyhow::{Context, Result};
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Variables with which git tells its hooks what repository they run in
pub const REPOSITORY_VARIABLES: [&str; 5] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_PREFIX",
];

/// Start of both hooks
const KEEP_MESSAGES_FROM_GIT: &str = r#"# Keep the messages of merges, and of commits that Git replays or combines.
git_dir=$(git rev-parse --git-dir)
for state in MERGE_HEAD SQUASH_MSG CHERRY_PICK_HEAD REVERT_HEAD rebase-merge rebase-apply; do
    [ ! -e "$git_dir/$state" ] || exit 0
done

"#;

pub struct GitHookManager {
    repo_path: PathBuf,
}

impl GitHookManager {
    /// Create a new Git hook manager for the given repository
    pub fn new<P: AsRef<Path>>(repo_path: P) -> Self {
        Self {
            repo_path: PathBuf::from(repo_path.as_ref()),
        }
    }

    /// Get the path to the directory where Git looks for this repository's hooks
    ///
    /// Git decides, because worktrees and `core.hooksPath` move it.
    pub fn hooks_dir(&self) -> PathBuf {
        self.git_path("hooks")
            .unwrap_or_else(|| self.repo_path.join(".git").join("hooks"))
    }

    /// Git in this repository, even when a hook of another one runs commitkit
    fn git(&self) -> Command {
        let mut git = Command::new("git");
        git.current_dir(&self.repo_path);
        for name in REPOSITORY_VARIABLES {
            git.env_remove(name);
        }
        git
    }

    fn git_path(&self, name: &str) -> Option<PathBuf> {
        let output = self
            .git()
            .args(["rev-parse", "--git-path", name])
            .output()
            .ok()
            .filter(|output| output.status.success())?;
        let path = String::from_utf8(output.stdout).ok()?;
        Some(self.repo_path.join(path.trim_end_matches(['\r', '\n'])))
    }

    /// Install both hooks, after checking that neither replaces someone else's
    pub fn install_hooks(&self) -> Result<()> {
        self.check_hook_can_be_written("prepare-commit-msg")?;
        self.check_hook_can_be_written("commit-msg")?;
        let before = ["prepare-commit-msg", "commit-msg"].map(|name| self.saved_hook(name));
        self.install_prepare_commit_msg_hook()
            .and_then(|()| self.install_commit_msg_hook())
            .map_err(|error| {
                // Do not leave a new hook next to an old or missing one
                let failed: Vec<String> = before
                    .iter()
                    .filter_map(|hook| hook.restore().err())
                    .map(|undo| undo.to_string())
                    .collect();
                if failed.is_empty() {
                    error
                } else {
                    error.context(format!("Could not undo it: {}", failed.join(", ")))
                }
            })
    }

    fn saved_hook(&self, hook_name: &str) -> SavedHook {
        let path = self.hooks_dir().join(hook_name);
        let state = fs::read(&path)
            .and_then(|content| Ok((content, fs::metadata(&path)?.permissions())))
            .ok();
        SavedHook { path, state }
    }

    /// The text that starts a comment in this repository's commit messages
    pub fn comment_prefix(&self) -> String {
        // Git uses the last of these. With "auto" it picks a character for each
        // message, and "#" is its first choice.
        Command::new("git")
            .current_dir(&self.repo_path)
            .args(["config", "--get-regexp", r"^core\.comment(char|string)$"])
            .output()
            .ok()
            .and_then(|output| String::from_utf8(output.stdout).ok())
            .and_then(|text| Some(text.lines().last()?.split_once(' ')?.1.to_string()))
            .filter(|prefix| !prefix.is_empty() && !prefix.eq_ignore_ascii_case("auto"))
            .unwrap_or_else(|| "#".to_string())
    }

    /// Refuse to replace someone else's hook or to change other repositories
    fn check_hook_can_be_written(&self, hook_name: &str) -> Result<()> {
        let hooks_dir = self.hooks_dir();
        // A relative path is a different folder in every repository
        let shared = self
            .git()
            .args(["config", "--show-scope", "--get", "core.hooksPath"])
            .output()
            .ok()
            .and_then(|output| String::from_utf8(output.stdout).ok())
            .is_some_and(|line| {
                line.split_once('\t').is_some_and(|(scope, path)| {
                    matches!(scope, "global" | "system")
                        && (path.starts_with(['/', '~']) || path.starts_with(".."))
                })
            });
        if shared {
            anyhow::bail!(
                "core.hooksPath makes all your repositories share the hooks in {}. \
                 Add commitkit to them by hand, or set core.hooksPath for this repository",
                hooks_dir.display()
            );
        }

        let hook_path = hooks_dir.join(hook_name);
        if hook_path.is_symlink() {
            anyhow::bail!(
                "{} is a link to another file. Add commitkit to that file by hand",
                hook_path.display()
            );
        }
        if hook_path.exists() && !fs::read_to_string(&hook_path)?.contains("# CommitKit ") {
            anyhow::bail!(
                "{} already exists. Move it away, or add commitkit to it by hand",
                hook_path.display()
            );
        }
        Ok(())
    }

    /// Check if a repository exists at the given path
    pub fn is_git_repo(&self) -> bool {
        self.repo_path.join(".git").exists()
    }

    /// Install the CommitKit prepare-commit-msg hook
    pub fn install_prepare_commit_msg_hook(&self) -> Result<()> {
        let hook_content = r#"#!/bin/sh
# CommitKit prepare-commit-msg hook
#
# This hook is called by "git commit" with the name of the file that has the
# commit message, followed by the description of the commit message's source.

# Only change messages given with -m or -F. In all other cases Git wrote the
# text, or there is only a template for the editor.
[ "$2" = "message" ] || exit 0

@KEEP@
# Replace the message only when commitkit succeeds, so that it is never lost.
if command -v commitkit > /dev/null 2>&1; then
    NEW_MSG=$(commitkit --prepare-msg="$(cat "$1")") && printf '%s\n' "$NEW_MSG" > "$1"
fi
exit 0
"#;

        self.write_hook("prepare-commit-msg", hook_content)
    }

    /// Install the CommitKit commit-msg hook for validation
    pub fn install_commit_msg_hook(&self) -> Result<()> {
        let hook_content = r#"#!/bin/sh
# CommitKit commit-msg hook
#
# This hook is called by "git commit" with one argument, the name of the file
# that has the commit message. The hook should exit with non-zero status after
# modifying the message file if it wants to stop the commit.

@KEEP@
# If commitkit is installed and available, use it to validate the commit message
if command -v commitkit > /dev/null 2>&1; then
    # Validate the commit message
    commitkit --validate "$1"
    exit $?
fi

# If commitkit is not available, allow the commit
exit 0
"#;

        self.write_hook("commit-msg", hook_content)
    }

    fn write_hook(&self, hook_name: &str, template: &str) -> Result<()> {
        self.check_hook_can_be_written(hook_name)?;
        self.ensure_hook_directory()?;

        let hook_path = self.hooks_dir().join(hook_name);
        let content = template.replace("@KEEP@\n", KEEP_MESSAGES_FROM_GIT);
        keep_changed_copy(&hook_path, &content)?;
        fs::write(&hook_path, content).context(format!("Failed to write {hook_name} hook"))?;

        // Make the hook executable
        #[cfg(unix)]
        {
            let mut perms = fs::metadata(&hook_path)?.permissions();
            perms.set_mode(0o755); // rwxr-xr-x
            fs::set_permissions(&hook_path, perms).context("Failed to set hook permissions")?;
        }

        Ok(())
    }

    /// Remove a git hook
    pub fn remove_hook(&self, hook_name: &str) -> Result<()> {
        let hook_path = self.hooks_dir().join(hook_name);

        if hook_path.exists() {
            fs::remove_file(&hook_path).context(format!("Failed to remove {} hook", hook_name))?;
        }

        Ok(())
    }

    /// Ensure the hooks directory exists
    fn ensure_hook_directory(&self) -> Result<()> {
        let hooks_dir = self.hooks_dir();

        if !hooks_dir.exists() {
            fs::create_dir_all(&hooks_dir).context("Failed to create hooks directory")?;
        }

        Ok(())
    }

    /// Check if a hook is installed
    pub fn is_hook_installed(&self, hook_name: &str) -> bool {
        let hook_path = self.hooks_dir().join(hook_name);
        hook_path.exists()
    }

    /// Find the root of the Git repository from any subdirectory
    pub fn find_repo_root(start_dir: &Path) -> Option<PathBuf> {
        let mut current = start_dir.to_path_buf();

        loop {
            if current.join(".git").exists() {
                return Some(current);
            }

            if !current.pop() {
                return None;
            }
        }
    }
}

/// A hook as it was before an installation
struct SavedHook {
    path: PathBuf,
    state: Option<(Vec<u8>, fs::Permissions)>,
}

impl SavedHook {
    /// Put back the content and the permissions, but touch only what changed
    fn restore(&self) -> std::io::Result<()> {
        let Some((content, permissions)) = &self.state else {
            return if self.path.exists() {
                fs::remove_file(&self.path)
            } else {
                Ok(())
            };
        };
        if fs::read(&self.path).ok().as_ref() != Some(content) {
            fs::write(&self.path, content)?;
        }
        if fs::metadata(&self.path)?.permissions() != *permissions {
            fs::set_permissions(&self.path, permissions.clone())?;
        }
        Ok(())
    }
}

/// Keep what a user may have added to a hook that is about to be updated
fn keep_changed_copy(hook_path: &Path, new_content: &str) -> Result<()> {
    let old = match fs::read(hook_path) {
        Ok(old) if old != new_content.as_bytes() => old,
        _ => return Ok(()),
    };
    // Never replace an earlier copy, or a file that a link points to
    let copy = (1..)
        .map(|n| hook_path.with_extension(format!("old{n}")))
        .find(|copy| !copy.exists() && !copy.is_symlink())
        .context("No free name for a copy of the old hook")?;
    fs::write(&copy, old).context("Failed to keep a copy of the old hook")?;
    eprintln!("The previous hook was saved as {}", copy.display());
    Ok(())
}

/// Matches the subject of a conventional commit: type, scope and description
pub fn conventional_subject() -> regex::Regex {
    regex::Regex::new(r"^(\w+)(?:\(([^()]+)\))?!?: (.+)$").unwrap()
}

/// Whether Git wrote this subject, and a prefix would only spoil it
pub fn is_git_subject(subject: &str) -> bool {
    [
        "Merge ",
        "Revert \"",
        "Reapply \"",
        "fixup! ",
        "squash! ",
        "amend! ",
    ]
    .iter()
    .any(|start| subject.starts_with(start))
}

pub struct CommitMessageValidator {
    min_subject_length: usize,
    max_subject_length: usize,
    required_types: Vec<String>,
    validate_scope: bool,
    comment_prefix: String,
}

impl Default for CommitMessageValidator {
    fn default() -> Self {
        Self {
            min_subject_length: 10,
            max_subject_length: 72,
            required_types: vec![
                "feat".to_string(),
                "fix".to_string(),
                "docs".to_string(),
                "style".to_string(),
                "refactor".to_string(),
                "perf".to_string(),
                "test".to_string(),
                "build".to_string(),
                "ci".to_string(),
                "chore".to_string(),
                "revert".to_string(),
            ],
            validate_scope: false,
            comment_prefix: "#".to_string(),
        }
    }
}

#[derive(Debug)]
pub enum ValidationError {
    InvalidFormat,
    InvalidType,
    SubjectTooShort,
    SubjectTooLong,
    InvalidScope,
}

impl CommitMessageValidator {
    /// Create a new commit message validator
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the minimum subject length
    pub fn min_subject_length(mut self, length: usize) -> Self {
        self.min_subject_length = length;
        self
    }

    /// Set the maximum subject length
    pub fn max_subject_length(mut self, length: usize) -> Self {
        self.max_subject_length = length;
        self
    }

    /// Set the required commit types
    pub fn required_types(mut self, types: Vec<String>) -> Self {
        self.required_types = types;
        self
    }

    /// Enable or disable scope validation
    pub fn validate_scope(mut self, validate: bool) -> Self {
        self.validate_scope = validate;
        self
    }

    /// Set the text that starts a comment, which Git removes from messages
    pub fn comment_prefix(mut self, prefix: String) -> Self {
        self.comment_prefix = prefix;
        self
    }

    /// Validate a commit message
    pub fn validate(&self, message: &str) -> Result<(), ValidationError> {
        // Git removes blank lines and comments before the subject
        let subject = message
            .lines()
            .find(|line| !line.trim().is_empty() && !line.starts_with(&self.comment_prefix))
            .unwrap_or("");
        if is_git_subject(subject) {
            return Ok(());
        }

        // Check if it follows the conventional commit format
        let captures = conventional_subject()
            .captures(subject)
            .ok_or(ValidationError::InvalidFormat)?;

        // Validate commit type
        let commit_type = captures.get(1).unwrap().as_str();
        if !self.required_types.iter().any(|t| t == commit_type) {
            return Err(ValidationError::InvalidType);
        }

        // Validate scope if required
        if self.validate_scope && captures.get(2).is_none() {
            return Err(ValidationError::InvalidScope);
        }

        // Validate subject text
        // The emoji that commitkit adds does not count
        let subject_text = captures.get(3).unwrap().as_str();
        let subject_text = crate::emoji::get_emoji_for_type(commit_type)
            .and_then(|emoji| subject_text.strip_prefix(emoji))
            .map_or(subject_text, str::trim_start);
        let length = subject_text.chars().count();
        if length < self.min_subject_length {
            return Err(ValidationError::SubjectTooShort);
        }

        if length > self.max_subject_length {
            return Err(ValidationError::SubjectTooLong);
        }

        Ok(())
    }

    /// Validate a commit message file
    pub fn validate_file<P: AsRef<Path>>(&self, path: P) -> Result<(), ValidationError> {
        let content =
            fs::read_to_string(path.as_ref()).map_err(|_| ValidationError::InvalidFormat)?;

        self.validate(&content)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::setup_test_repo;

    fn git(dir: &Path, args: &[&str]) {
        let status = GitHookManager::new(dir).git().args(args).status();
        assert!(status.unwrap().success(), "git {args:?}");
    }

    fn validate(message: &str) -> bool {
        CommitMessageValidator::new().validate(message).is_ok()
    }

    #[test]
    fn accepts_what_the_specification_allows() {
        assert!(validate("feat!: drop the old parser"));
        assert!(validate("fix(api/v2)!: handle empty input"));
        assert!(validate("\n# a comment\nfix: handle empty input\n"));
        assert!(!validate("handle empty input"));
        assert!(!validate("fix(): handle empty input"));
        assert!(!validate("# only a comment\n"));
    }

    #[test]
    fn accepts_subjects_written_by_git() {
        assert!(validate("Merge branch 'side'"));
        assert!(validate("Revert \"feat: add a parser\""));
        assert!(validate("fixup! feat: add a parser"));
    }

    #[test]
    fn counts_characters_and_not_bytes() {
        let validator = CommitMessageValidator::new().max_subject_length(10);
        assert!(validator.validate("fix: éééééééééé").is_ok());
        assert!(validator.validate("fix: ééééééééééé").is_err());
    }

    #[test]
    fn keeps_a_hook_it_did_not_write() {
        let repo = setup_test_repo();
        let manager = GitHookManager::new(repo.path());
        let hook = manager.hooks_dir().join("commit-msg");
        fs::create_dir_all(manager.hooks_dir()).unwrap();
        fs::write(&hook, "#!/bin/sh\necho mine\n").unwrap();

        assert!(manager.install_hooks().is_err());
        assert!(fs::read_to_string(&hook).unwrap().contains("echo mine"));
        assert!(!manager.is_hook_installed("prepare-commit-msg"));

        manager.remove_hook("commit-msg").unwrap();
        manager.install_hooks().unwrap();
        for (added, copy) in [("first", "old1"), ("second", "old2")] {
            fs::write(&hook, format!("# CommitKit commit-msg hook\n{added}\n")).unwrap();
            manager.install_hooks().expect("its own hooks are updated");
            let kept = fs::read_to_string(hook.with_extension(copy)).unwrap();
            assert!(kept.contains(added));
        }
    }

    #[test]
    fn installs_where_git_looks() {
        let repo = setup_test_repo();
        git(repo.path(), &["config", "core.hooksPath", ".husky"]);
        GitHookManager::new(repo.path()).install_hooks().unwrap();
        assert!(repo.path().join(".husky/commit-msg").exists());
    }
}
