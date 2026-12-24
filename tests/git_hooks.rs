// SPDX-FileCopyrightText: 2026 Thomas Vincent <thomasvincent@gmail.com>
// SPDX-License-Identifier: MIT

//! Commit with real git after `commitkit --install-hooks`.
//!
//! Every command gets its own home directory and git configuration, so these
//! tests cannot reach the ones of the person who runs them.

#![cfg(unix)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use tempfile::TempDir;

struct Repo {
    home: TempDir,
    dir: PathBuf,
}

impl Repo {
    fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        fs::write(
            home.path().join("gitconfig"),
            "[user]\nname = T\nemail = t@example.com\n[init]\ndefaultBranch = main\n",
        )
        .unwrap();
        let dir = home.path().join("repo");
        fs::create_dir(&dir).unwrap();
        let repo = Self { home, dir };
        repo.git(&["init", "-q"]);
        repo.git(&["commit", "-q", "--allow-empty", "-m", "root"]);
        repo
    }

    fn command(&self, program: &str, args: &[&str], dir: &Path) -> Output {
        let bin = Path::new(env!("CARGO_BIN_EXE_commitkit")).parent().unwrap();
        let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
        Command::new(program)
            .args(args)
            .current_dir(dir)
            .env("PATH", path)
            .env("HOME", self.home.path())
            .env("GIT_CONFIG_GLOBAL", self.home.path().join("gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_EDITOR", "true")
            .env("LC_ALL", "C")
            .output()
            .unwrap()
    }

    fn git(&self, args: &[&str]) -> bool {
        self.command("git", args, &self.dir).status.success()
    }

    fn install(&self) -> Output {
        self.command("commitkit", &["--install-hooks"], &self.dir)
    }

    /// Commit with these arguments and return the new message, if any
    fn commit(&self, args: &[&str]) -> Option<String> {
        self.git(&[&["commit", "--allow-empty"], args].concat())
            .then(|| self.last_message())
    }

    fn last_message(&self) -> String {
        let output = self.command("git", &["log", "-1", "--format=%B"], &self.dir);
        String::from_utf8(output.stdout).unwrap().trim().to_string()
    }
}

fn installed() -> Repo {
    let repo = Repo::new();
    let output = repo.install();
    assert!(output.status.success(), "{output:?}");
    repo
}

#[test]
fn messages_given_on_the_command_line() {
    let repo = installed();
    for (given, committed) in [
        ("update the parser", "chore: 🧹 update the parser"),
        ("- drop the old thing", "chore: 🧹 - drop the old thing"),
        ("feat: add an option\n\nWhy", "feat: add an option\n\nWhy"),
        ("feat!: drop the old parser", "feat!: drop the old parser"),
        ("fix(api/v2): accept nothing", "fix(api/v2): accept nothing"),
    ] {
        assert_eq!(repo.commit(&["-m", given]).as_deref(), Some(committed));
    }
}

#[test]
fn closing_the_editor_cancels_the_commit() {
    let repo = installed();
    assert_eq!(repo.commit(&[]), None);
    assert_eq!(repo.last_message(), "root");
}

#[test]
fn messages_written_in_the_editor() {
    let repo = installed();
    let write = |subject: &str| {
        format!("sh -c 'echo \"{subject}\" | cat - \"$1\" > \"$1.x\"; mv \"$1.x\" \"$1\"' --")
    };
    let editor = write("fix: repair the thing");
    let output = commit_with_editor(&repo, &editor);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(repo.last_message(), "fix: repair the thing");

    let editor = write("no type at all");
    assert!(!commit_with_editor(&repo, &editor).status.success());
}

fn commit_with_editor(repo: &Repo, editor: &str) -> Output {
    let script = "GIT_EDITOR=$1 git commit --allow-empty";
    repo.command("sh", &["-c", script, "sh", editor], &repo.dir)
}

#[test]
fn messages_written_by_git() {
    let repo = installed();
    repo.git(&["checkout", "-q", "-b", "side"]);
    repo.commit(&["-m", "feat: work on the side"]);
    repo.git(&["checkout", "-q", "main"]);
    assert!(repo.git(&["merge", "--no-ff", "--no-edit", "side"]));
    assert_eq!(repo.last_message(), "Merge branch 'side'");

    fs::write(repo.dir.join("file"), "text").unwrap();
    repo.git(&["add", "file"]);
    repo.commit(&["-m", "feat: add a file"]);
    assert!(repo.git(&["revert", "--no-edit", "HEAD"]));
    assert!(repo
        .last_message()
        .starts_with("Revert \"feat: add a file\""));
}

#[test]
fn installs_for_a_worktree() {
    let repo = Repo::new();
    repo.git(&["worktree", "add", "-q", "../tree"]);
    let tree = repo.home.path().join("tree");
    let output = repo.command("commitkit", &["--install-hooks"], &tree);
    assert!(output.status.success(), "{output:?}");
    assert!(repo.dir.join(".git/hooks/commit-msg").exists());
}

#[test]
fn leaves_hooks_shared_by_all_repositories_alone() {
    let repo = Repo::new();
    let shared = repo.home.path().join("shared");
    fs::create_dir(&shared).unwrap();
    repo.git(&[
        "config",
        "--global",
        "core.hooksPath",
        shared.to_str().unwrap(),
    ]);
    let output = repo.install();
    assert!(!output.status.success());
    let message = String::from_utf8(output.stderr).unwrap();
    assert!(message.contains("core.hooksPath"), "{message}");
    assert_eq!(fs::read_dir(&shared).unwrap().count(), 0);
}
