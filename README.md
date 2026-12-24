# Ling 令 · Winc

在编辑器里按 **Alt+L** 复制 `src/main.rs:8`，选中多行时复制 `src/main.rs:8-12`。在 Windows 文件树里选中多个文件，按同一快捷键可复制多条相对路径，每行一条。

Windows 本地 Git 项目中，在 HEAD 与工作区的差异视图里选中代码，按 **Alt+L** 也能复制引用。建议选择有辨识度的代码，方便定位行号。

[下载安装包](https://github.com/luoyou/winc-link/releases/latest) · [完整快捷键和使用说明](plugins/ling/README.md) · [原版 VS Code Ling](https://github.com/luoyou/ling)

## 安装

**v1.2.0**　[Windows x64](https://github.com/luoyou/winc-link/releases/download/v1.2.0/luoyou.ling-1.2.0-windows-x86_64.zip) · [Linux x64](https://github.com/luoyou/winc-link/releases/download/v1.2.0/luoyou.ling-1.2.0-linux-x86_64.zip) · [SHA-256](https://github.com/luoyou/winc-link/releases/download/v1.2.0/SHA256SUMS)

1. 使用 Winc 0.3.1030 或更新版本。下载与你的操作系统和处理器对应的 Release ZIP，保留压缩包原样。
2. 打开「设置 → 插件」，选择从 ZIP 安装，启用 Ling，允许启动随包的 Rust 程序。
3. 打开项目文件夹试用 Alt+L。Windows x64 也可以直接从 `plugins/ling` 文件夹安装。

无需安装 Rust 或 Python。Git 快捷操作需本地 Git。Linux 和 macOS 的文件跳转需能从 PATH 找到 `winc`。文件树多选快捷键仅支持 Windows 本地项目，其他系统或远程项目请用文件树右键「复制相对路径」。PHP 的 Ctrl+单击为可选功能，详见[配置说明](plugins/ling/README.md#php)。

## 常用快捷键

| 按键 | 操作 |
| --- | --- |
| Alt+L | 复制代码引用或相对路径 |
| Alt+Shift+L | 将选中代码或当前行连同路径、行号复制为 Markdown（本地编辑器） |
| Alt+I | 跳进后面第一对空引号、圆括号、方括号或花括号 |
| Alt+;、Alt+,、Alt+. | 在行尾补符号，PHP 中用 `->` 代替点号 |
| Alt+Q Alt+E | 在文件树中定位当前文件 |
| Alt+Q Alt+. | 在行尾添加 ` => ` |
| Alt+Q Alt+0 | 补全缺失的右圆括号 |
| Alt+Q Alt+D、Alt+Q Alt+C | 跳转到 PHP 类或生成 PSR-4 类模板 |
| Alt+G Alt+H、Alt+G Alt+P | 查看最近提交标题、拉取 |
| Alt+G Alt+C | 确认后暂存整个仓库的更改、提交并推送，包括未忽略的新文件 |
| Alt+G Alt+M | 使用 Winc 配置的模型在提交视图生成提交说明 |

## 从源码构建

使用稳定版 Rust，先在仓库根目录运行 `cargo test --locked`。Git 测试只操作临时的本地裸仓库。Windows 版本的 Winc 清单、片段、许可证、说明和已编译程序放在 `plugins/ling`。如需替换为本机编译的版本，在 PowerShell 中执行以下命令。

```powershell
cargo build --locked --release
Copy-Item target/release/winc-link.exe plugins/ling/winc-link.exe -Force
$winc = "C:\Program Files\winc\winc.exe"
& $winc plugin check plugins/ling | Out-String
New-Item -ItemType Directory -Force dist | Out-Null
& $winc plugin pack plugins/ling -o dist/luoyou.ling-1.2.0-windows-x86_64.zip | Out-String
```

Linux 和 macOS 安装 jq 和 zip 后运行 `bash scripts/package-unix.sh`，该脚本在临时目录中生成原生程序和对应平台的清单。

## 设计与许可

[Winc 声明式清单](plugins/ling/plugin.json) 负责快捷键、片段、菜单和权限。编辑器 Alt+L 调用 Winc 的 `copyReference`。Windows 文件树多选通过前台 Winc 的 Ctrl+C 取得文件列表，详见 [Windows 实现](src/windows.rs)。Rust 程序同时提供文本处理和可选的 PHP 语言服务器。

沿用 [Apache-2.0](LICENSE)。分发包中的 [LICENSE](plugins/ling/LICENSE) 附第三方许可。
