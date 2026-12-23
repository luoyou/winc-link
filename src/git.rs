use anyhow::{Context, Result, ensure};
use std::{path::Path, process::Command};

fn git(root: &Path, args: &[&str]) -> Result<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .context("找不到 Git 或启动失败")?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    ensure!(
        out.status.success(),
        "git {} 失败。{}",
        args[0],
        if stderr.trim().is_empty() {
            stdout.trim()
        } else {
            stderr.trim()
        }
    );
    Ok(stdout.trim_end().to_owned())
}

pub fn history(root: &Path) -> Result<String> {
    // A new repository has no HEAD. Keep manual input available.
    let log = git(root, &["log", "-16", "--no-merges", "--format=%s"]).unwrap_or_default();
    let mut messages = Vec::new();
    for line in log.lines() {
        let subject = line.trim().replace('\t', " ");
        if !subject.is_empty()
            && !subject.to_ascii_lowercase().starts_with("merge ")
            && !messages.contains(&subject)
        {
            messages.push(subject);
        }
    }
    Ok(messages.join("\n"))
}

pub fn commit(root: &Path, message: &str, choice: &str) -> Result<String> {
    let message = if message.trim().is_empty() && choice != "manual" {
        choice
    } else {
        message
    }
    .trim();
    ensure!(!message.is_empty(), "请输入提交信息或选择一条历史信息");
    let top = git(root, &["rev-parse", "--show-toplevel"])?;
    ensure!(
        Path::new(&top).canonicalize()? == root.canonicalize()?,
        "请打开 Git 仓库根目录，避免提交其他目录的更改"
    );
    git(root, &["add", "-A", "--", "."])?;
    git(root, &["commit", "-m", message])?;
    git(root, &["push"]).context("已在本地提交，推送失败，请检查上游后单独推送")?;
    Ok("已提交并推送".into())
}
