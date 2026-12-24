use anyhow::{Context, Result};

// Winc counts Unicode scalar values, and treats CRLF as one newline.
fn lines(mut text: &str) -> impl Iterator<Item = &str> {
    let mut done = false;
    std::iter::from_fn(move || {
        if done {
            return None;
        }
        if let Some(i) = text.find(['\r', '\n']) {
            let line = &text[..i];
            text = &text[i + if text[i..].starts_with("\r\n") { 2 } else { 1 }..];
            Some(line)
        } else {
            done = true;
            Some(text)
        }
    })
}

pub fn line(text: &str, row: usize) -> Result<&str> {
    lines(text).nth(row.wrapping_sub(1)).context("行号无效")
}

fn byte_column(line: &str, column: usize) -> Result<usize> {
    line.char_indices()
        .map(|(i, _)| i)
        .chain([line.len()])
        .nth(column.wrapping_sub(1))
        .context("选区列号无效")
}

pub fn markdown(
    text: &str,
    file: &std::path::Path,
    anchor: (usize, usize),
    caret: (usize, usize),
) -> Result<String> {
    let (first, left) = anchor.min(caret);
    let (last, right) = anchor.max(caret);
    let mut rows = lines(text).skip(first.wrapping_sub(1));
    let start = rows.next().context("选区行号无效")?;
    let mut code = String::new();
    if anchor == caret {
        code.push_str(start);
    } else if first == last {
        code.push_str(&start[byte_column(start, left)?..byte_column(start, right)?]);
    } else {
        code.push_str(&start[byte_column(start, left)?..]);
        for row in first + 1..=last {
            let content = rows.next().context("选区行号无效")?;
            code.push('\n');
            if row == last {
                code.push_str(&content[..byte_column(content, right)?]);
            } else {
                code.push_str(content);
            }
        }
    }
    let end = last - usize::from(last > first && right == 1);
    let range = if first == end {
        first.to_string()
    } else {
        format!("{first}-{end}")
    };
    let path = file
        .to_string_lossy()
        .replace(std::path::MAIN_SEPARATOR, "/");
    let ext = file
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let language = match ext.as_str() {
        "rs" => "rust",
        "py" => "python",
        "js" | "mjs" | "cjs" => "javascript",
        "ts" | "mts" | "cts" => "typescript",
        "cs" => "csharp",
        "sh" => "bash",
        "md" => "markdown",
        "yml" => "yaml",
        s if s.bytes().all(|b| b.is_ascii_alphanumeric()) => s,
        _ => "",
    };
    // A fence must be longer than any backtick run inside the snippet.
    let ticks = |s: &str| s.split(|c| c != '`').map(str::len).max().unwrap_or(0) + 1;
    let inline = "`".repeat(ticks(&path));
    let fence = "`".repeat(ticks(&code).max(3));
    if !code.ends_with('\n') {
        code.push('\n');
    }
    Ok(format!(
        "{inline}{path}:{range}{inline}\n\n{fence}{language}\n{code}{fence}"
    ))
}

fn closing(c: char) -> Option<char> {
    match c {
        '(' => Some(')'),
        '[' => Some(']'),
        '{' => Some('}'),
        _ => None,
    }
}

fn quote(c: char) -> bool {
    matches!(c, '\'' | '"' | '\u{60}')
}

pub fn next_slot(text: &str, row: usize, column: usize) -> Option<(usize, usize)> {
    for (r, content) in lines(text).enumerate().skip(row.saturating_sub(1)) {
        let mut inside = None;
        let mut chars = content.chars().enumerate().peekable();
        while let Some((i, ch)) = chars.next() {
            if ch == '\\' {
                chars.next();
                continue;
            }
            if let Some(q) = inside {
                if ch == q {
                    inside = None;
                }
                continue;
            }
            if quote(ch) {
                inside = Some(ch);
            }
            let target = (r + 1, i + 2);
            if target > (row, column)
                && let Some(end) = inside.or_else(|| closing(ch))
                && chars.peek().is_some_and(|&(_, next)| next == end)
            {
                return Some(target);
            }
        }
    }
    None
}

fn insertion(line: &str, wanted: char, ext: &str) -> Option<usize> {
    let mut stack = Vec::new();
    let mut inside = None;
    let mut chars = line.char_indices();
    let mut end = line.len();
    while let Some((i, ch)) = chars.next() {
        if let Some(q) = inside {
            if ch == '\\' {
                chars.next();
            } else if ch == q {
                inside = None;
            }
            continue;
        }
        if quote(ch) {
            inside = Some(ch);
            continue;
        }
        let suffix = &line[i..];
        let comment = (matches!(ext, "py" | "php") && ch == '#')
            || (ext != "py" && (suffix.starts_with("//") || suffix.starts_with("/*")));
        let block = wanted == ')'
            && stack == [')']
            && ((ch == '{'
                && matches!(suffix.trim_end(), "{" | "{}")
                && matches!(
                    line.trim_start().split([' ', '\t', '(']).next()?,
                    "if" | "else" | "while" | "for" | "switch" | "catch" | "function"
                ))
                || (ext == "py" && ch == ':' && suffix.trim_end() == ":"));
        if comment || block {
            end = i;
            break;
        }
        if let Some(right) = closing(ch) {
            stack.push(right);
        } else if matches!(ch, ')' | ']' | '}') {
            if stack.last() == Some(&ch) {
                stack.pop();
            } else if stack.contains(&ch) && stack.last() == Some(&wanted) {
                end = i;
                break;
            } else {
                return None;
            }
        }
    }
    if inside.is_some() || stack.last() != Some(&wanted) {
        return None;
    }
    let before = line[..end].trim_end();
    Some(
        before
            .strip_suffix([';', ','])
            .unwrap_or(before)
            .trim_end()
            .len(),
    )
}

pub fn complete(mut text: String, row: usize, wanted: char, ext: &str) -> Result<String> {
    let current = line(&text, row)?;
    if let Some(i) = insertion(current, wanted, ext) {
        let start = current.as_ptr() as usize - text.as_ptr() as usize;
        text.insert(start + i, wanted);
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn slots_are_unicode_aware_and_strictly_forward() {
        let text = "🙂(x, '', \"\", [], {}, ())\r\nfoo()";
        let mut cursor = (1, 1);
        for target in [(1, 7), (1, 11), (1, 15), (1, 19), (1, 23), (2, 5)] {
            assert_eq!(next_slot(text, cursor.0, cursor.1), Some(target));
            cursor = target;
        }
        assert_eq!(next_slot(text, 2, 5), None);
        assert_eq!(next_slot(r"'a\'()' []", 1, 1), Some((1, 10)));
    }

    #[test]
    fn context_aware_delimiters() {
        for (ch, input, output) in [
            (')', "call('(';", "call('(');"),
            (')', "call() // (", "call() // ("),
            (')', "f(x; // note", "f(x); // note"),
            (')', "f([x", "f([x"),
            (')', "if (check {", "if (check) {"),
            (')', "if (ok({a: 1})) {", "if (ok({a: 1})) {"),
            (']', "f(a[1);", "f(a[1]);"),
            (']', "[]", "[]"),
            ('}', "let x = {a: 2;", "let x = {a: 2};"),
            ('}', "x", "x"),
        ] {
            assert_eq!(
                complete(format!("🙂\r\n{input}\r\n"), 2, ch, "ts").unwrap(),
                format!("🙂\r\n{output}\r\n")
            );
        }
        assert_eq!(
            complete("if (n // 2:".into(), 1, ')', "py").unwrap(),
            "if (n // 2):"
        );
    }
}
