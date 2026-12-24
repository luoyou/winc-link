use anyhow::{Context, Result, ensure};
use std::{path::Path, process::Command};

#[cfg(any(windows, test))]
pub fn diff_reference(root: &Path, copied: &str) -> Result<String> {
    use std::io::Read;
    use std::process::Stdio;

    let needle = copied.replace("\r\n", "\n");
    let needle = needle.strip_suffix('\n').unwrap_or(&needle);
    ensure!(!needle.trim().is_empty(), "请选中非空代码再复制");
    // Read both sides together. NUL-separated numstat preserves Unicode and
    // whitespace in paths without having to unquote Git's patch headers.
    let mut child = Command::new("git")
        .current_dir(root)
        .args([
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--relative",
            "--no-renames",
            "--numstat",
            "-z",
            "-U1000000",
            "--output-indicator-new=+",
            "--output-indicator-old=-",
            "--output-indicator-context= ",
            "HEAD",
            "--",
            ".",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    const LIMIT: u64 = 32 * 1024 * 1024;
    let mut data = Vec::new();
    let read = child
        .stdout
        .take()
        .unwrap()
        .take(LIMIT + 1)
        .read_to_end(&mut data);
    let status = child.wait()?;
    read?;
    ensure!(
        data.len() as u64 <= LIMIT,
        "变更文件过大，请在编辑器中复制引用"
    );
    ensure!(status.success(), "无法读取 Git 工作区差异");
    let patch = String::from_utf8_lossy(&data);
    let (stats, body) = patch
        .split_once("\0\0")
        .context("当前项目没有可定位的 Git 变更")?;
    let mut files = stats.split('\0');
    let mut found = None;
    let mut multiple_rows = false;
    for file in body.split("\ndiff --git ") {
        let path = files
            .next()
            .and_then(|s| s.splitn(3, '\t').nth(2))
            .context("无法解析变更路径")?;
        let mut sides = [String::new(), String::new()];
        let mut first = [0, 0];
        let mut in_hunk = false;
        for line in file.lines() {
            if line.starts_with("@@ ") {
                ensure!(!in_hunk, "文件过大，请在编辑器中复制引用");
                for (slot, range) in first.iter_mut().zip(line.split_whitespace().skip(1)) {
                    *slot = range[1..].split(',').next().unwrap().parse::<usize>()?;
                }
                in_hunk = true;
            } else if in_hunk {
                for (side, marker) in sides.iter_mut().zip(['-', '+']) {
                    if line.starts_with(marker) || line.starts_with(' ') {
                        side.push_str(&line[1..]);
                        side.push('\n');
                    }
                }
            }
        }
        for (side, start) in sides.iter().zip(first) {
            let mut last = 0;
            let mut row = start;
            for (offset, _) in side.match_indices(needle) {
                row += side[last..offset].bytes().filter(|&c| c == b'\n').count();
                last = offset;
                if let Some((prev, prev_row)) = found {
                    ensure!(prev == path, "代码对应多个文件，请扩大选区后重试");
                    multiple_rows |= row != prev_row;
                }
                found = Some((path, row));
            }
        }
    }
    let (path, row) = found.context("未在 Git 变更中找到选区，请保存文件或选择更多代码")?;
    if multiple_rows {
        return Ok(path.to_owned());
    }
    let end = row + needle.bytes().filter(|&c| c == b'\n').count();
    Ok(if end == row {
        format!("{path}:{row}")
    } else {
        format!("{path}:{row}-{end}")
    })
}

#[cfg(test)]
#[test]
fn diff_references_on_both_sides() {
    use std::fs;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    git(root, &["init"]).unwrap();
    let file = root.join("中文 file.txt");
    fs::write(&file, "same\nold line\nend\n").unwrap();
    fs::write(root.join("a.txt"), "before\n").unwrap();
    git(root, &["add", "."]).unwrap();
    git(
        root,
        &[
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "user.name=Test",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            "base",
        ],
    )
    .unwrap();
    fs::write(&file, "same\nnew line\nnext\nend").unwrap();
    fs::write(root.join("a.txt"), "new line\n").unwrap();
    let reference = |text| diff_reference(root, text).unwrap();
    assert_eq!(reference("old line\r\n"), "中文 file.txt:2");
    assert_eq!(reference("ew line\r\nnex"), "中文 file.txt:2-3");
    assert_eq!(reference("same"), "中文 file.txt:1");
    assert_eq!(reference("end"), "中文 file.txt");
    assert!(diff_reference(root, "new line").is_err());
    assert!(diff_reference(root, "missing").is_err());
    assert!(diff_reference(root, "  ").is_err());
}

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
