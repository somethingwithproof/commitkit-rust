// SPDX-License-Identifier: MIT

use std::process::Command;

#[test]
fn export_stats_without_the_text_summary_limit() {
    let repo = tempfile::tempdir().unwrap();
    let command = |program: &str| {
        let mut cmd = Command::new(program);
        for name in commitkit::hooks::REPOSITORY_VARIABLES {
            cmd.env_remove(name);
        }
        cmd.current_dir(repo.path())
            .env("HOME", repo.path())
            .env("GIT_CONFIG_GLOBAL", repo.path().join("gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .env("GIT_AUTHOR_DATE", "2024-06-01T12:00:00Z")
            .env("GIT_AUTHOR_EMAIL", "test@example.com");
        cmd
    };
    let stats = |format: &str| {
        let output = command(env!("CARGO_BIN_EXE_commitkit"))
            .args(["--stats", "--format", format, "--days", "30"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{:?}", output.stderr);
        String::from_utf8(output.stdout).unwrap()
    };

    assert!(command("git")
        .args(["init", "-q"])
        .status()
        .unwrap()
        .success());
    assert_eq!(stats("csv"), "dimension,key,count\n");

    for i in 0..=6 {
        let mut commit = command("git");
        commit
            .args(["commit", "-q", "--allow-empty", "--no-gpg-sign", "-m"])
            .arg(format!("feat(a|{i}): change"))
            .env("GIT_AUTHOR_NAME", format!("Doe, \"A\" {i}"));
        if i == 0 {
            commit.env("GIT_COMMITTER_DATE", "2001-01-01T00:00:00Z");
        }
        assert!(commit.status().unwrap().success());
    }

    let json = stats("json");
    let counts: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(counts["total_commits"], 6);
    assert_eq!(counts["type_counts"]["feat"], 6);
    assert_eq!(counts["scope_counts"].as_object().unwrap().len(), 6);
    assert_eq!(counts["contributors"].as_object().unwrap().len(), 6);
    assert_eq!(counts["commits_by_date"]["2024-06-01"], 6);
    assert_eq!(json.trim(), counts.to_string());

    let csv = stats("csv");
    let mut reader = csv::Reader::from_reader(csv.as_bytes());
    let rows: Vec<(String, String, usize)> =
        reader.deserialize().collect::<Result<_, _>>().unwrap();
    assert_eq!(rows[0], ("type".into(), "feat".into(), 6));
    for i in 1..=6 {
        assert_eq!(rows[i], ("scope".into(), format!("a|{i}"), 1));
        assert_eq!(
            rows[i + 6],
            ("contributor".into(), format!("Doe, \"A\" {i}"), 1)
        );
    }
    assert_eq!(rows[13], ("date".into(), "2024-06-01".into(), 6));
    assert_eq!(rows.len(), 14);
}
