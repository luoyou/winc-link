use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};
use tempfile::tempdir;

fn binary() -> Command {
    Command::new(env!("CARGO_BIN_EXE_winc-link"))
}

#[test]
fn shipped_commands_and_permissions_match() {
    let plugin: Value = serde_json::from_str(include_str!("../plugins/ling/plugin.json")).unwrap();
    assert_eq!(plugin["version"], env!("CARGO_PKG_VERSION"));
    let exe = &plugin["permissions"][0]["command"];
    assert_eq!(exe, "${plugin:dir}/winc-link.exe");
    let keys = plugin["contributes"]["keybindings"].as_array().unwrap();
    let copy: Vec<_> = keys.iter().filter(|k| k["key"] == "alt+l").collect();
    assert_eq!(copy[0]["steps"][0]["command"], "copyReference");
    assert_eq!(copy[1]["command"], "luoyou.ling.tree");
    assert_ne!(copy[0]["when"], copy[1]["when"]);
    assert!(
        keys.iter()
            .any(|k| k["key"] == "alt+shift+l" && k["command"] == "luoyou.ling.markdown")
    );
    for cmd in plugin["contributes"]["commands"].as_array().unwrap() {
        assert_eq!(&cmd["command"], exe);
        assert_eq!(cmd["shell"], false);
        assert_eq!(cmd["id"], cmd["args"][0]);
        if cmd["id"] == "markdown" {
            assert_eq!(cmd["stdin"], "document");
            assert_eq!(cmd["output"], "clipboard");
        }
        if cmd["id"] == "commit" {
            assert!(cmd["confirm"].is_string());
        }
    }
}

#[test]
fn markdown_uses_editor_text_and_unicode_selection() {
    let tmp = tempdir().unwrap();
    let copy = |coords: [&str; 4]| {
        let mut child = binary()
            .arg("markdown")
            .arg(tmp.path())
            .arg(tmp.path().join("app/示例.php"))
            .args(coords)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all("😀你好\r\n  echo 1;\r\n```".as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success());
        String::from_utf8(out.stdout).unwrap()
    };
    assert_eq!(
        copy(["2", "4", "2", "4"]),
        "`app/示例.php:2`\n\n```php\n  echo 1;\n```"
    );
    assert_eq!(
        copy(["1", "2", "1", "3"]),
        "`app/示例.php:1`\n\n```php\n你\n```"
    );
    assert_eq!(
        copy(["3", "1", "1", "2"]),
        "`app/示例.php:1-2`\n\n```php\n你好\n  echo 1;\n```"
    );
    assert_eq!(
        copy(["3", "1", "3", "4"]),
        "`app/示例.php:3`\n\n````php\n```\n````"
    );
}

#[test]
fn multiple_paths_are_one_per_line() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let output = binary()
        .arg("paths")
        .arg(root)
        .arg(root.join("src/a b.rs"))
        .arg(root.join("文档/测试.md"))
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "src/a b.rs\n文档/测试.md"
    );
    let outside = binary()
        .arg("paths")
        .arg(root)
        .arg(root.parent().unwrap().join("outside"))
        .output()
        .unwrap();
    assert!(!outside.status.success());
    assert!(outside.stdout.is_empty());
}

#[test]
fn php_config_starts_a_framed_server() {
    let output = binary().arg("lsp-config").output().unwrap();
    let config: Value = serde_json::from_slice(&output.stdout).unwrap();
    let command = &config["lsp"]["commands"]["php"];
    let mut server = Command::new(command["command"].as_str().unwrap())
        .arg(command["args"][0].as_str().unwrap())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = server.stdin.take().unwrap();
    for (i, method) in ["initialize", "shutdown", "exit"].into_iter().enumerate() {
        let body = json!({"jsonrpc":"2.0","id":i,"method":method,"params":{}}).to_string();
        write!(stdin, "Content-Length: {}\r\n\r\n{}", body.len(), body).unwrap();
    }
    drop(stdin);
    let out = server.wait_with_output().unwrap();
    assert!(out.status.success());
    let replies = String::from_utf8(out.stdout).unwrap();
    assert!(replies.contains(r#""definitionProvider":true"#));
    assert_eq!(replies.matches("Content-Length:").count(), 2);
}

fn isolated(cmd: &mut Command) -> &mut Command {
    let null = if cfg!(windows) { "NUL" } else { "/dev/null" };
    cmd.env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", null)
        .env("GIT_AUTHOR_NAME", "Ling Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
        .env("GIT_COMMITTER_NAME", "Ling Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = isolated(&mut Command::new("git"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

#[test]
fn commit_push_is_confined_to_a_local_fixture() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    let work = root.join("work");
    let remote = root.join("local.git");
    git(root, &["init", "-b", "main", "work"]);
    git(root, &["init", "--bare", "-b", "main", "local.git"]);
    git(
        &work,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    fs::write(work.join("first"), "first").unwrap();
    let commit = |message: &str, choice: &str| {
        isolated(&mut binary())
            .arg("commit")
            .arg(&work)
            .args([message, choice])
            .output()
            .unwrap()
    };
    assert!(!commit(" ", "manual").status.success());
    assert_eq!(git(&work, &["diff", "--cached", "--name-only"]), "");
    git(&work, &["add", "first"]);
    git(&work, &["commit", "-m", "initial"]);
    git(&work, &["push", "--set-upstream", "origin", "main"]);
    fs::write(work.join("added"), "second").unwrap();
    assert!(commit("消息 & $(test)", "manual").status.success());
    assert_eq!(git(&remote, &["show", "HEAD:added"]), "second");
    assert!(!commit("", "initial").status.success());
    let log = isolated(&mut binary())
        .arg("history")
        .arg(&work)
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8(log.stdout).unwrap(),
        "消息 & $(test)\ninitial"
    );
}
