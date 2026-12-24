//! Outside editable documents Winc can copy either files or diff text.
use anyhow::{Result, bail, ensure};
use std::{
    ffi::OsString,
    os::windows::ffi::OsStringExt,
    path::PathBuf,
    ptr::null_mut,
    thread::sleep,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE},
    System::{
        DataExchange::{
            CloseClipboard, GetClipboardData, GetClipboardOwner, GetClipboardSequenceNumber,
            OpenClipboard,
        },
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        },
        Memory::{GlobalLock, GlobalSize, GlobalUnlock},
        Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW},
    },
    UI::{
        Input::KeyboardAndMouse::*,
        Shell::DragQueryFileW,
        WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId},
    },
};

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        // Only successfully opened process and snapshot handles are wrapped.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

pub fn host() -> Result<(u32, PathBuf)> {
    // SAFETY: entries have the SDK-defined size. Handles stay alive until
    // the corresponding enumeration and process-image query finish.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        ensure!(snapshot != INVALID_HANDLE_VALUE, "无法确定 Winc 进程");
        let snapshot = Handle(snapshot);
        let mut info = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = Process32FirstW(snapshot.0, &mut info);
        while ok != 0 && info.th32ProcessID != std::process::id() {
            ok = Process32NextW(snapshot.0, &mut info);
        }
        ensure!(ok != 0, "无法确定父进程");
        let pid = info.th32ParentProcessID;
        let proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        ensure!(!proc.is_null(), "无法读取 Winc 程序路径");
        let proc = Handle(proc);
        let mut buf = vec![0u16; 32768];
        let mut size = buf.len() as u32;
        ensure!(
            QueryFullProcessImageNameW(proc.0, 0, buf.as_mut_ptr(), &mut size) != 0,
            "无法获取 Winc 路径"
        );
        let path = PathBuf::from(OsString::from_wide(&buf[..size as usize]));
        ensure!(
            path.file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case("winc.exe")),
            "请从 Winc 启动"
        );
        Ok((pid, path))
    }
}

fn key(code: u16, flags: u32) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: code,
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}

struct Clipboard;
impl Drop for Clipboard {
    fn drop(&mut self) {
        unsafe {
            CloseClipboard();
        }
    }
}

pub enum Selection {
    Files(Vec<PathBuf>),
    Text(String),
}

fn read_selection(pid: u32) -> Result<Option<Selection>> {
    // SAFETY: HDROP belongs to the open clipboard and is queried only inside
    // the guard's lifetime. Each buffer includes room for the trailing NUL.
    unsafe {
        if OpenClipboard(null_mut()) == 0 {
            return Ok(None);
        }
        let _clipboard = Clipboard;
        // Shell file drops can be owned by a clipboard broker. As before,
        // require a fresh sequence and validate paths against the project.
        let drop = GetClipboardData(15); // CF_HDROP
        if drop.is_null() {
            let mut owner = 0;
            GetWindowThreadProcessId(GetClipboardOwner(), &mut owner);
            if owner != 0 && owner != pid {
                return Ok(None);
            }
            let data = GetClipboardData(13); // CF_UNICODETEXT
            if data.is_null() {
                return Ok(None);
            }
            let len = GlobalSize(data) / 2;
            ensure!(len <= 4 * 1024 * 1024, "请缩小选区");
            let ptr = GlobalLock(data).cast::<u16>();
            ensure!(!ptr.is_null(), "无法读取复制的代码");
            // Copy the bounded, NUL-terminated text before releasing the lock.
            let units = std::slice::from_raw_parts(ptr, len);
            let end = units.iter().position(|&n| n == 0).unwrap_or(len);
            let text = String::from_utf16(&units[..end]);
            GlobalUnlock(data);
            return Ok(Some(Selection::Text(text?)));
        }
        let count = DragQueryFileW(drop, u32::MAX, null_mut(), 0);
        let mut paths = Vec::new();
        for i in 0..count {
            let size = DragQueryFileW(drop, i, null_mut(), 0);
            ensure!((1..=32768).contains(&size), "无效的文件路径");
            let mut buf = vec![0u16; size as usize + 1];
            ensure!(
                DragQueryFileW(drop, i, buf.as_mut_ptr(), size + 1) == size,
                "无法读取文件路径"
            );
            paths.push(PathBuf::from(OsString::from_wide(&buf[..size as usize])));
        }
        Ok(Some(Selection::Files(paths)))
    }
}

pub fn selection() -> Result<Selection> {
    let (pid, _) = host()?;
    let hwnd = unsafe { GetForegroundWindow() };
    let focus = || -> Result<()> {
        let mut owner = 0;
        // SAFETY: Windows validates the HWND. We only query its owner.
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut owner);
            ensure!(
                owner == pid && hwnd == GetForegroundWindow(),
                "请保持当前 Winc 窗口在前台"
            );
        }
        Ok(())
    };
    focus()?;
    let start = Instant::now();
    let held = [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN, VK_C, VK_L];
    while held
        .iter()
        .any(|&k| unsafe { GetAsyncKeyState(k.into()) < 0 })
    {
        ensure!(
            start.elapsed() < Duration::from_millis(1500),
            "请松开 Alt+L 后重试"
        );
        sleep(Duration::from_millis(10));
    }
    let inputs = [
        key(VK_CONTROL, 0),
        key(VK_C, 0),
        key(VK_C, KEYEVENTF_KEYUP),
        key(VK_CONTROL, KEYEVENTF_KEYUP),
    ];
    let previous = unsafe { GetClipboardSequenceNumber() };
    focus()?;
    // SAFETY: send one fixed, contiguous array to the verified foreground host.
    let sent = unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            size_of::<INPUT>() as i32,
        )
    };
    ensure!(sent as usize == inputs.len(), "无法向 Winc 发送复制快捷键");
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(1200) {
        sleep(Duration::from_millis(15));
        focus()?;
        if previous != unsafe { GetClipboardSequenceNumber() }
            && let Some(selection) = read_selection(pid)?
        {
            return Ok(selection);
        }
    }
    bail!("请在差异视图中选择代码或在文件树中选择文件，并确认 Ctrl+C 可用")
}
