//! Which app has focus when you start dictating (for per-app style and the AI-chat skip).

use saymuse_core::AppContext;

pub struct Foreground {
    pub context: AppContext,
    /// Linux terminal emulators paste with Ctrl+Shift+V instead of Ctrl+V.
    pub is_terminal: bool,
}

const LINUX_TERMINALS: &[&str] = &[
    "gnome-terminal-server", "gnome-terminal", "konsole", "kitty", "alacritty", "xterm", "tilix", "terminator",
    "wezterm-gui", "org.wezfurlong.wezterm", "xfce4-terminal", "foot", "ghostty", "com.mitchellh.ghostty", "ptyxis",
];

pub fn current() -> Foreground {
    let (process, title) = raw();
    let is_terminal =
        cfg!(target_os = "linux") && process.as_deref().is_some_and(|p| LINUX_TERMINALS.contains(&p.to_lowercase().as_str()));
    Foreground { context: AppContext::classify(process.as_deref(), title.as_deref(), None), is_terminal }
}

#[cfg(windows)]
fn raw() -> (Option<String>, Option<String>) {
    use windows::core::PWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId};
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return (None, None);
        }
        let mut title_buf = [0u16; 512];
        let n = GetWindowTextW(hwnd, &mut title_buf);
        let title = (n > 0).then(|| String::from_utf16_lossy(&title_buf[..n as usize]));
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let mut process = None;
        if let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            if QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok() {
                let path = String::from_utf16_lossy(&buf[..len as usize]);
                process = path.rsplit(['\\', '/']).next().map(String::from);
            }
            let _ = CloseHandle(handle);
        }
        (process, title)
    }
}

#[cfg(target_os = "linux")]
fn raw() -> (Option<String>, Option<String>) {
    x11_active_window().unwrap_or((None, None))
}

/// _NET_ACTIVE_WINDOW → WM_CLASS + _NET_WM_NAME. On Wayland this only sees XWayland windows.
#[cfg(target_os = "linux")]
fn x11_active_window() -> Option<(Option<String>, Option<String>)> {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt};
    let (conn, screen) = x11rb::connect(None).ok()?;
    let root = conn.setup().roots[screen].root;
    let atom = |name: &[u8]| conn.intern_atom(false, name).ok()?.reply().ok().map(|r| r.atom);
    let active = atom(b"_NET_ACTIVE_WINDOW")?;
    let reply = conn.get_property(false, root, active, AtomEnum::WINDOW, 0, 1).ok()?.reply().ok()?;
    let window = reply.value32()?.next()?;
    if window == 0 {
        return Some((None, None));
    }
    let class = conn
        .get_property(false, window, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 256)
        .ok()?
        .reply()
        .ok()
        .map(|r| {
            // "instance\0Class\0": the instance name is lowercase and matches our tables.
            String::from_utf8_lossy(&r.value).split('\0').next().unwrap_or("").to_string()
        })
        .filter(|s| !s.is_empty());
    let utf8 = atom(b"UTF8_STRING")?;
    let net_wm_name = atom(b"_NET_WM_NAME")?;
    let title = conn
        .get_property(false, window, net_wm_name, utf8, 0, 1024)
        .ok()?
        .reply()
        .ok()
        .map(|r| String::from_utf8_lossy(&r.value).to_string())
        .filter(|s| !s.is_empty());
    Some((class, title))
}

#[cfg(not(any(windows, target_os = "linux")))]
fn raw() -> (Option<String>, Option<String>) {
    (None, None)
}
