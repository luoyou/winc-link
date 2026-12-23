use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::{
    cmp::Reverse,
    fs,
    path::{Path, PathBuf},
};

fn identifier(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c == '_' || c.is_alphabetic())
        && chars.all(|c| c == '_' || c.is_alphanumeric())
}

fn mappings(root: &Path) -> Result<Vec<(String, PathBuf)>> {
    let mut result = Vec::new();
    let file = root.join("composer.json");
    if file.is_file() {
        let data = fs::read_to_string(file)?;
        let data: Value = serde_json::from_str(data.trim_start_matches('\u{feff}'))?;
        for field in ["autoload", "autoload-dev"] {
            if let Some(entries) = data[field]["psr-4"].as_object() {
                for (prefix, dirs) in entries {
                    let dirs = dirs
                        .as_array()
                        .map(Vec::as_slice)
                        .unwrap_or_else(|| std::slice::from_ref(dirs));
                    for name in dirs.iter().filter_map(Value::as_str) {
                        let path = Path::new(name);
                        if !path.is_absolute()
                            && let Ok(folder) = root.join(path).canonicalize()
                            && folder.starts_with(root)
                        {
                            result.push((prefix.trim_end_matches('\\').to_owned(), folder));
                        }
                    }
                }
            }
        }
    }
    result.push((String::new(), root.to_owned()));
    Ok(result)
}

pub fn class(root: &Path, file: &Path, text: &str) -> Result<String> {
    ensure!(
        matches!(text.trim(), "" | "<?" | "<?php"),
        "仅在空文件或只有 <?php 的文件中生成类"
    );
    let root = root.canonicalize()?;
    let dir = file.parent().context("缺少文件目录")?.canonicalize()?;
    let stem = file
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| identifier(s))
        .context("无效的 PHP 类名")?;
    let mut entries = mappings(&root)?;
    entries.sort_by_key(|(_, path)| Reverse(path.components().count()));
    for (prefix, folder) in entries {
        if let Ok(relative) = dir.strip_prefix(folder) {
            let mut names: Vec<_> = prefix.split('\\').filter(|s| !s.is_empty()).collect();
            for part in relative.iter() {
                names.push(part.to_str().context("无效的命名空间")?);
            }
            ensure!(names.iter().all(|s| identifier(s)), "无效的 PHP 命名空间");
            let namespace = if names.is_empty() {
                String::new()
            } else {
                format!("namespace {};\n\n", names.join("\\"))
            };
            let body = format!(
                "<?php\ndeclare(strict_types=1);\n\n{namespace}final class {stem}\n{{\n\n}}\n"
            );
            return Ok(if text.contains("\r\n") {
                body.replace('\n', "\r\n")
            } else {
                body
            });
        }
    }
    bail!("文件不在项目内")
}

fn string_at(line: &str, column: usize) -> Option<String> {
    let mut open = None;
    let mut iter = line.char_indices().enumerate();
    while let Some((i, (at, ch))) = iter.next() {
        if let Some((q, start, first)) = open {
            if ch == '\\' {
                iter.next();
            } else if q == ch {
                if (first..=i + 1).contains(&column) {
                    let value: &str = &line[start..at];
                    let name = value.trim_start_matches('\\').replace("\\\\", "\\");
                    return (name.contains('\\') && name.split('\\').all(identifier))
                        .then_some(name);
                }
                open = None;
            }
        } else if matches!(ch, '\'' | '"') {
            open = Some((ch, at + 1, i + 1));
        }
    }
    None
}

pub fn definition(root: &Path, line: &str, column: usize) -> Result<Option<PathBuf>> {
    let Some(name) = string_at(line, column) else {
        return Ok(None);
    };
    let root = root.canonicalize()?;
    let mut entries = mappings(&root)?;
    entries.sort_by_key(|(prefix, _)| Reverse(prefix.len()));
    for (prefix, folder) in entries {
        let tail = if prefix.is_empty() {
            &name
        } else if let Some(t) = name
            .strip_prefix(&prefix)
            .and_then(|s| s.strip_prefix('\\'))
        {
            t
        } else {
            continue;
        };
        let mut file = folder;
        file.extend(tail.split('\\'));
        file.set_extension("php");
        if let Ok(path) = file.canonicalize()
            && path.starts_with(&root)
            && path.is_file()
        {
            return Ok(Some(path));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn composer_and_class_navigation() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let file = root.join("src/Models/User.php");
        fs::create_dir_all(file.parent().unwrap())?;
        fs::write(&file, "")?;
        fs::write(
            root.join("composer.json"),
            r#"{"autoload":{"psr-4":{"App\\":["lib","src"],"App\\Entities\\":"src/Models"}}}"#,
        )?;
        let result = class(root, &file, "<?php")?;
        assert!(result.contains("namespace App\\Entities;"));
        assert!(result.contains("final class User"));
        assert!(class(root, &file, "<?php echo 42;").is_err());
        assert!(!class(root, &root.join("Foo.php"), "")?.contains("namespace"));
        let line = r#"'X\Y' "App\\Entities\\User""#;
        assert_eq!(definition(root, line, 10)?, Some(file.canonicalize()?));
        assert_eq!(definition(root, line, 3)?, None);
        assert_eq!(definition(root, line, 6)?, None);
        assert_eq!(
            definition(root, r"'\src\Models\User'", 5)?,
            Some(file.canonicalize()?)
        );
        assert_eq!(definition(root, r"'..\secret'", 3)?, None);
        Ok(())
    }
}
