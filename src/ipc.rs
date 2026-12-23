use std::sync::mpsc::{self, Receiver};

#[cfg(windows)]
const PIPE_NAME: &str = r"\\.\pipe\LWGit_SingleInstance_v1";

/// If an LWGit instance is already running, send `repo_path` (or empty string to focus)
/// over the named pipe and return `true` so the caller can exit immediately.
#[cfg(windows)]
pub fn try_forward_to_running_instance(repo_path: Option<&str>) -> bool {
    use std::io::Write;
    let Ok(mut file) = std::fs::OpenOptions::new().write(true).open(PIPE_NAME) else {
        return false;
    };
    let payload = repo_path.unwrap_or("");
    let _ = writeln!(file, "{payload}");
    let _ = file.flush();
    true
}

#[cfg(not(windows))]
pub fn try_forward_to_running_instance(_repo_path: Option<&str>) -> bool {
    false
}

/// Start a background named-pipe listener that forwards incoming repository paths
/// from newly launched LWGit processes (e.g. Explorer right-click) to the running UI.
#[cfg(windows)]
pub fn start_ipc_server(ctx: eframe::egui::Context) -> Receiver<String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE};
    use windows::Win32::Storage::FileSystem::{ReadFile, PIPE_ACCESS_INBOUND};
    use windows::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
        PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
    };

    let (tx, rx) = mpsc::channel::<String>();

    std::thread::spawn(move || {
        let pipe_w: Vec<u16> = OsStr::new(PIPE_NAME)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        loop {
            let handle = unsafe {
                CreateNamedPipeW(
                    PCWSTR(pipe_w.as_ptr()),
                    PIPE_ACCESS_INBOUND,
                    PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                    PIPE_UNLIMITED_INSTANCES,
                    4096,
                    4096,
                    0,
                    None,
                )
            };

            if handle == INVALID_HANDLE_VALUE {
                std::thread::sleep(std::time::Duration::from_millis(500));
                continue;
            }

            let connected = unsafe {
                let res: windows::core::Result<()> = ConnectNamedPipe(handle, None);
                match res {
                    Ok(()) => true,
                    Err(e) => e.code() == ERROR_PIPE_CONNECTED.to_hresult(),
                }
            };

            if connected {
                let mut data = Vec::new();
                let mut buf = [0u8; 1024];
                loop {
                    let mut read_bytes: u32 = 0;
                    let ok = unsafe {
                        ReadFile(handle, Some(&mut buf), Some(&mut read_bytes), None).is_ok()
                    };
                    if !ok || read_bytes == 0 {
                        break;
                    }
                    data.extend_from_slice(&buf[..read_bytes as usize]);
                }

                let text = String::from_utf8_lossy(&data);
                for line in text.lines() {
                    if tx.send(line.trim().to_string()).is_err() {
                        unsafe {
                            let _ = DisconnectNamedPipe(handle);
                            let _ = CloseHandle(handle);
                        }
                        return;
                    }
                }
                ctx.request_repaint();
            }

            unsafe {
                let _ = DisconnectNamedPipe(handle);
                let _ = CloseHandle(handle);
            }
        }
    });

    rx
}

#[cfg(not(windows))]
pub fn start_ipc_server(_ctx: eframe::egui::Context) -> Receiver<String> {
    let (_tx, rx) = mpsc::channel::<String>();
    rx
}
