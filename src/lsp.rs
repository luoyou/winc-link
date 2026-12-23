//! Optional stdio language server. Winc advertises UTF-32 and full sync.
use crate::{editor, php};
use anyhow::{Context, Result, ensure};
use percent_encoding::{NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::{BufRead, Write},
    path::{Path, PathBuf},
};

fn local_path(uri: &str) -> Option<PathBuf> {
    let raw = uri
        .strip_prefix("file:///")
        .or_else(|| uri.strip_prefix("file://localhost/"))?;
    let path = percent_decode_str(raw).decode_utf8().ok()?;
    #[cfg(windows)]
    let path = PathBuf::from(path.replace('/', "\\"));
    #[cfg(not(windows))]
    let path = Path::new("/").join(&*path);
    path.is_absolute().then_some(path)
}

fn uri(file: &Path) -> Option<String> {
    let value = file.to_str()?;
    #[cfg(windows)]
    let value = format!(
        "/{}",
        value
            .strip_prefix(r"\\?\")
            .unwrap_or(value)
            .replace('\\', "/")
    );
    const ENCODE: percent_encoding::AsciiSet = NON_ALPHANUMERIC
        .remove(b'/')
        .remove(b':')
        .remove(b'-')
        .remove(b'.')
        .remove(b'_')
        .remove(b'~');
    Some(format!(
        "file://{}",
        utf8_percent_encode(value.as_ref(), &ENCODE)
    ))
}

struct Server {
    root: PathBuf,
    docs: HashMap<String, String>,
    utf32: bool,
}

impl Server {
    fn handle(&mut self, method: &str, p: &Value) -> Option<Value> {
        if method == "initialize" {
            if let Some(root) = p["rootUri"].as_str().and_then(local_path) {
                self.root = root;
            }
            self.utf32 = p["capabilities"]["general"]["positionEncodings"]
                .as_array()
                .is_some_and(|list| list.iter().any(|enc| enc == "utf-32"));
            return Some(json!({"capabilities": {
                "positionEncoding": if self.utf32 { "utf-32" } else { "utf-16" },
                "textDocumentSync": 1, "definitionProvider": true,
                "completionProvider": {"triggerCharacters": ["?", "p"]}
            }}));
        }
        let doc = &p["textDocument"];
        let id = doc["uri"].as_str()?;
        match method {
            "textDocument/didOpen" => {
                self.docs.insert(id.into(), doc["text"].as_str()?.into());
            }
            "textDocument/didClose" => {
                self.docs.remove(id);
            }
            "textDocument/didChange" => {
                let change = p["contentChanges"].as_array()?.last()?;
                if change.get("range").is_none() {
                    self.docs.insert(id.into(), change["text"].as_str()?.into());
                }
            }
            "textDocument/definition" | "textDocument/completion" => {
                let path = local_path(id)?;
                if !path.starts_with(&self.root) {
                    return None;
                }
                let text = self.docs.get(id)?;
                let pos = &p["position"];
                let row = pos["line"].as_u64()? as usize;
                let line = editor::line(text, row.checked_add(1)?).ok()?;
                let mut col = pos["character"].as_u64()? as usize;
                if !self.utf32 {
                    let mut units = 0;
                    col = line
                        .chars()
                        .take_while(|c| {
                            units += c.len_utf16();
                            units <= col
                        })
                        .count();
                }
                let start = json!({"line":0,"character":0});
                if method == "textDocument/definition" {
                    let file = php::definition(&self.root, line, col.checked_add(1)?).ok()??;
                    return Some(json!({"uri":uri(&file)?, "range":{"start":start,"end":start}}));
                }
                if row == 0
                    && matches!(text.trim(), "<?" | "<?php")
                    && line.chars().take(col).collect::<String>().trim() == text.trim()
                {
                    let class = php::class(&self.root, &path, text).ok()?;
                    let body = class
                        .trim_end()
                        .replace("\r\n", "\n")
                        .replace('\\', "\\\\")
                        .replace("{\n\n", "{\n\t$0\n");
                    let stem = path.file_stem()?.to_str()?;
                    return Some(json!([{
                        "label":format!("<?php · {stem}"), "kind":7, "filterText":format!("<?php php {stem}"),
                        "insertTextFormat":2, "textEdit":{"range":{"start":start,"end":pos},"newText":body}
                    }]));
                }
            }
            _ => {}
        }
        None
    }
}

pub fn serve(mut input: impl BufRead, mut output: impl Write) -> Result<()> {
    let mut server = Server {
        root: std::env::current_dir()?,
        docs: HashMap::new(),
        utf32: false,
    };
    loop {
        let mut len = None;
        loop {
            let mut header = String::new();
            if input.read_line(&mut header)? == 0 {
                return Ok(());
            }
            if header.trim().is_empty() {
                break;
            }
            if let Some((key, v)) = header.split_once(':')
                && key.eq_ignore_ascii_case("Content-Length")
            {
                len = Some(v.trim().parse::<usize>()?);
            }
        }
        let len = len.context("缺少 Content-Length")?;
        ensure!(len <= 64 * 1024 * 1024, "LSP 消息过大");
        let mut body = vec![0; len];
        input.read_exact(&mut body)?;
        let request: Value = serde_json::from_slice(&body)?;
        let Some(method) = request["method"].as_str() else {
            continue;
        };
        if method == "exit" {
            return Ok(());
        }
        let result = server.handle(method, &request["params"]);
        if let Some(id) = request.get("id") {
            let reply = json!({"jsonrpc":"2.0","id":id,"result":result}).to_string();
            write!(output, "Content-Length: {}\r\n\r\n{reply}", reply.len())?;
            output.flush()?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lsp_round_trip() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let file = root.join("测试 dir/Model.php");
        std::fs::create_dir(file.parent().unwrap())?;
        std::fs::write(&file, "")?;
        let doc = json!({"uri":uri(&file).unwrap()});
        let mut server = Server {
            root: root.to_owned(),
            docs: HashMap::new(),
            utf32: false,
        };
        server.handle(
            "textDocument/didOpen",
            &json!({"textDocument":{"uri":doc["uri"],"text":"<?php"}}),
        );
        let params = json!({"textDocument":doc,"position":{"line":0,"character":5}});
        assert!(server.handle("textDocument/completion", &params).is_none()); // Invalid namespace
        let file = root.join("App/Model.php");
        std::fs::create_dir(file.parent().unwrap())?;
        std::fs::write(&file, "")?;
        let id = uri(&file).unwrap();
        let params = json!({"textDocument":{"uri":id},"position":{"line":0,"character":5}});
        server.handle(
            "textDocument/didOpen",
            &json!({"textDocument":{"uri":id,"text":"<?php"}}),
        );
        let result = server.handle("textDocument/completion", &params).unwrap();
        assert!(
            result[0]["textEdit"]["newText"]
                .as_str()
                .unwrap()
                .contains("class Model")
        );
        server.handle(
            "textDocument/didChange",
            &json!({"textDocument":{"uri":id},"contentChanges":[{"text":"🙂'App\\Model'"}]}),
        );
        assert_eq!(
            server.handle("textDocument/definition", &params).unwrap()["uri"],
            uri(&file.canonicalize()?).unwrap()
        );
        Ok(())
    }
}
