mod editor;
mod git;
mod lsp;
mod php;
#[cfg(windows)]
mod windows;

use anyhow::{Context, Result, bail, ensure};
use std::{
    env,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

fn relative_paths(root: &Path, paths: &[PathBuf]) -> Result<String> {
    ensure!(!paths.is_empty(), "请先在文件树中选择文件");
    let mut result = Vec::new();
    for path in paths {
        let relative = if let Ok(local) = path.strip_prefix(root) {
            local.to_owned()
        } else {
            // CF_HDROP may expand an 8.3 root. Resolve only the parent to retain symlink names.
            let parent = path.parent().context("找不到文件目录")?.canonicalize()?;
            parent
                .strip_prefix(root.canonicalize()?)
                .context("请对不同项目的文件分别复制")?
                .join(path.file_name().context("找不到文件名")?)
        };
        let name = relative.to_str().context("文件名不是 UTF-8")?;
        result.push(if name.is_empty() {
            ".".to_owned()
        } else {
            name.replace(std::path::MAIN_SEPARATOR, "/")
        });
    }
    Ok(result.join("\n"))
}

fn goto(path: &Path, row: usize, col: usize) -> Result<String> {
    #[cfg(windows)]
    let exe = windows::host()?.1;
    #[cfg(not(windows))]
    let exe = "winc";
    Command::new(exe)
        .args(["--goto", &format!("{}:{row}:{col}", path.display())])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("无法启动 Winc")?;
    Ok(String::new())
}

fn document() -> Result<String> {
    let mut text = String::new();
    io::stdin().read_to_string(&mut text)?;
    Ok(text)
}

fn run(args: &[String]) -> Result<String> {
    let (action, args) = args.split_first().context("缺少命令")?;
    match (action.as_str(), args) {
        ("--version", []) => Ok(env!("CARGO_PKG_VERSION").into()),
        #[cfg(windows)]
        ("tree", [root]) => match windows::selection()? {
            windows::Selection::Files(paths) => relative_paths(Path::new(root), &paths),
            windows::Selection::Text(text) => git::diff_reference(Path::new(root), &text),
        },
        ("paths", [root, paths @ ..]) => relative_paths(
            Path::new(root),
            &paths.iter().map(PathBuf::from).collect::<Vec<_>>(),
        ),
        ("markdown", [root, file, r1, c1, r2, c2]) => {
            let file = Path::new(file);
            editor::markdown(
                &document()?,
                file.strip_prefix(root).unwrap_or(file),
                (r1.parse()?, c1.parse()?),
                (r2.parse()?, c2.parse()?),
            )
        }
        ("history", [root]) => git::history(Path::new(root)),
        ("commit", [root, message, choice]) => git::commit(Path::new(root), message, choice),
        ("lsp-config", []) => Ok(serde_json::to_string_pretty(&serde_json::json!({
            "lsp": {"commands": {"php": {"command": env::current_exe()?, "args": ["lsp"]}}}
        }))?),
        ("lsp", []) => {
            lsp::serve(io::stdin().lock(), io::stdout().lock())?;
            Ok(String::new())
        }
        ("class", [root, file]) => php::class(Path::new(root), Path::new(file), &document()?),
        ("definition", [root, _, row, col]) => {
            let text = document()?;
            let line = editor::line(&text, row.parse()?)?;
            let file = php::definition(Path::new(root), line, col.parse()?)?
                .context("未找到光标处字符串对应的 PHP 类文件")?;
            goto(&file, 1, 1)
        }
        ("next", [file, row, col]) => {
            match editor::next_slot(&document()?, row.parse()?, col.parse()?) {
                Some((r, c)) => goto(Path::new(file), r, c),
                None => Ok("后面没有空引号或空括号".into()),
            }
        }
        ("paren" | "square" | "brace", [file, row, _]) => {
            let close = match action.as_str() {
                "paren" => ')',
                "square" => ']',
                _ => '}',
            };
            let ext = Path::new(file)
                .extension()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase();
            editor::complete(document()?, row.parse()?, close, &ext)
        }
        _ => bail!("不支持的命令或参数数量不正确"),
    }
}

fn main() -> Result<()> {
    let output = run(&env::args().skip(1).collect::<Vec<_>>())?;
    io::stdout().write_all(output.as_bytes())?;
    Ok(())
}
