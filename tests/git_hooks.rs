// SPDX-FileCopyrightText: 2026 Thomas Vincent <thomasvincent@gmail.com>
// SPDX-License-Identifier: MIT

//! Commit with real git after `commitkit --install-hooks`.
//!
//! Every command gets its own home directory and git configuration, so these
//! tests cannot reach the ones of the person who runs them.

#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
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
        let mut command = Command::new(program);
        for name in commitkit::hooks::REPOSITORY_VARIABLES {
            command.env_remove(name);
        }
        command
            .args(args)
            .current_dir(dir)
            .env("PATH", path)
            .env("HOME", self.home.path())
            .env("GIT_CONFIG_GLOBAL", self.home.path().join("gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("GIT_CONFIG_COUNT")
            .env_remove("GIT_CONFIG_PARAMETERS")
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
        ("#123 update the parser", "chore: 🧹 #123 update the parser"),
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

#[test]
fn comments_start_with_the_configured_character() {
    let repo = installed();
    let editor = |text: &str| format!("sh -c 'printf \"{text}\" > \"$1\"' --");
    let hidden = editor("#123 no type\\n\\nfix: repair the parser\\n");
    let commented = editor("; a comment\\nfix: repair the parser\\n");

    assert!(repo.git(&["config", "core.commentChar", ";"]));
    assert!(!commit_with_editor(&repo, &hidden).status.success());
    let output = commit_with_editor(&repo, &commented);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(repo.last_message(), "fix: repair the parser");

    assert!(repo.git(&["config", "core.commentChar", "AUTO"]));
    let commented = editor("# a comment\\nfix: repair it again\\n");
    let output = commit_with_editor(&repo, &commented);
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn a_failed_install_changes_neither_hook() {
    let repo = Repo::new();
    let hooks = repo.dir.join(".git/hooks");
    fs::create_dir_all(&hooks).unwrap();
    let first = hooks.join("prepare-commit-msg");
    let second = hooks.join("commit-msg");
    let old = "#!/bin/sh\n# CommitKit old hook\n";
    fs::write(&second, old).unwrap();
    fs::set_permissions(&second, fs::Permissions::from_mode(0o444)).unwrap();
    if fs::OpenOptions::new().write(true).open(&second).is_ok() {
        return; // root can write to every file
    }

    for previous in [None, Some(old)] {
        let _ = fs::remove_file(&first);
        if let Some(content) = previous {
            fs::write(&first, content).unwrap();
            // Turned off by its owner
            fs::set_permissions(&first, fs::Permissions::from_mode(0o644)).unwrap();
        }
        assert!(!repo.install().status.success());
        assert_eq!(fs::read_to_string(&first).ok().as_deref(), previous);
        if previous.is_some() {
            let mode = fs::metadata(&first).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o644);
        }
        assert_eq!(fs::read_to_string(&second).unwrap(), old);
    }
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

#[test]
fn a_relative_shared_path_belongs_to_the_repository() {
    let repo = Repo::new();
    repo.git(&["config", "--global", "core.hooksPath", ".hooks"]);
    assert!(repo.install().status.success());
    assert!(repo.dir.join(".hooks/commit-msg").exists());
}

#[test]
fn ignores_the_repository_of_a_running_hook() {
    let (repo, other) = (Repo::new(), Repo::new());
    let script = "GIT_DIR=$1/.git commitkit --install-hooks";
    let output = repo.command(
        "sh",
        &["-c", script, "sh", other.dir.to_str().unwrap()],
        &repo.dir,
    );
    assert!(output.status.success(), "{output:?}");
    assert!(repo.dir.join(".git/hooks/commit-msg").exists());
    assert!(!other.dir.join(".git/hooks/commit-msg").exists());
}

#[test]
fn keeps_messages_of_replayed_and_combined_commits() {
    let repo = Repo::new();
    repo.git(&["config", "core.commentChar", ";"]);
    repo.git(&["checkout", "-q", "-b", "side"]);
    for name in ["one", "two"] {
        fs::write(repo.dir.join(name), name).unwrap();
        repo.git(&["add", name]);
        repo.commit(&["-m", &format!("Old style {name}")]);
    }
    repo.git(&["checkout", "-q", "main"]);
    repo.git(&["commit", "-q", "--allow-empty", "-m", "Move main"]);
    assert!(repo.install().status.success());

    repo.git(&["checkout", "-q", "-b", "picked"]);
    assert!(repo.git(&["cherry-pick", "side"]));
    assert_eq!(repo.last_message(), "Old style two");

    repo.git(&["checkout", "-q", "-b", "merged", "main"]);
    assert!(repo.git(&["merge", "--no-ff", "-m", "Bring in the side", "side"]));
    assert_eq!(repo.last_message(), "Bring in the side");

    repo.git(&["checkout", "-q", "-b", "squashed", "main"]);
    repo.git(&["merge", "--squash", "side"]);
    assert!(repo.git(&["commit", "--no-edit"]));
    assert!(repo.last_message().starts_with("Squashed commit"));

    repo.git(&["checkout", "-q", "side"]);
    assert!(repo.git(&["rebase", "main"]));
    assert_eq!(repo.last_message(), "Old style two");

    let squash = "GIT_SEQUENCE_EDITOR='sed -i.bak 2s/pick/squash/' git rebase -i main";
    let output = repo.command("sh", &["-c", squash], &repo.dir);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(repo.last_message(), "Old style one\n\nOld style two");

    // Afterwards the hooks work as before
    let message = repo.commit(&["-m", "update the parser"]);
    assert_eq!(message.as_deref(), Some("chore: 🧹 update the parser"));
}

#[test]
fn the_hook_leaves_the_message_when_it_should_not_change_it() {
    let repo = installed();
    let file = repo.dir.join("message");
    fs::write(&file, "update the parser\n").unwrap();
    let hook = repo.dir.join(".git/hooks/prepare-commit-msg");
    let hook = hook.to_str().unwrap();
    let text = || fs::read_to_string(&file).unwrap();

    repo.command(hook, &["message", "template"], &repo.dir);
    assert_eq!(text(), "update the parser\n");

    let fake = repo.home.path().join("fake");
    fs::create_dir(&fake).unwrap();
    let failing = "printf '#!/bin/sh\nexit 1\n' > \"$1/commitkit\"; chmod +x \"$1/commitkit\"; \
                   PATH=$1:$PATH \"$2\" message message";
    let output = repo.command(
        "sh",
        &["-c", failing, "sh", fake.to_str().unwrap(), hook],
        &repo.dir,
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(text(), "update the parser\n");

    repo.command(hook, &["message", "message"], &repo.dir);
    assert_eq!(text(), "chore: 🧹 update the parser\n");
}

#[test]
fn does_not_write_through_a_link() {
    let repo = Repo::new();
    let outside = repo.home.path().join("outside");
    let hook = repo.dir.join(".git/hooks/commit-msg");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&outside, &hook).unwrap();
    assert!(!repo.install().status.success());
    assert!(!outside.exists());
}

#[test]
fn the_added_emoji_does_not_make_a_subject_too_long() {
    let repo = installed();
    let subject = "a".repeat(72);
    let message = repo.commit(&["-m", &subject]);
    assert_eq!(message, Some(format!("chore: 🧹 {subject}")));
    assert_eq!(repo.commit(&["-m", &"a".repeat(73)]), None);
}
