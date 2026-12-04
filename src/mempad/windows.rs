use std::{
    ffi::{OsStr, OsString},
    io,
    os::windows::ffi::OsStrExt,
    path::Path,
    ptr::{null, null_mut},
    sync::{
        Arc, Weak,
        atomic::{AtomicBool, Ordering},
    },
};

use windows_sys::Win32::{
    Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, HWND, LPARAM, LRESULT, WPARAM},
    System::{
        Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize},
        Registry::*,
        RemoteDesktop::{
            NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification,
            WTSUnRegisterSessionNotification,
        },
    },
    UI::{
        Shell::{
            DefSubclassProc, RemoveWindowSubclass, SHCNE_ASSOCCHANGED, SHCNF_IDLIST,
            SHChangeNotify, SHOpenFolderAndSelectItems, SHParseDisplayName, SetWindowSubclass,
        },
        WindowsAndMessaging::{
            GetWindowDisplayAffinity, PBT_APMSUSPEND, SetWindowDisplayAffinity,
            WDA_EXCLUDEFROMCAPTURE, WDA_MONITOR, WDA_NONE, WM_NCDESTROY, WM_POWERBROADCAST,
            WM_QUERYENDSESSION, WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK,
        },
    },
};
use winit::{
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::Window,
};

#[derive(Clone, Copy, Default)]
pub enum Capture {
    #[default]
    Off,
    Excluded,
    Monitor,
}

#[derive(Default)]
pub struct Desktop {
    window: Option<Weak<Window>>,
    clear: Arc<AtomicBool>,
    pub capture: Capture,
    pub session_registered: bool,
}

struct Session {
    wake: cpui::Waker,
    clear: Arc<AtomicBool>,
}

fn hwnd(window: &Window) -> Option<HWND> {
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as HWND),
        _ => None,
    }
}

impl Desktop {
    pub fn attach(&mut self, window: &Arc<Window>, wake: cpui::Waker) -> io::Result<()> {
        let handle = hwnd(window).ok_or_else(|| io::Error::other("无法获取 Windows 窗口"))?;
        let window = Arc::downgrade(window);
        self.window = Some(window);
        self.capture = Capture::Off;
        self.session_registered = false;
        let session = Box::new(Session {
            wake,
            clear: Arc::clone(&self.clear),
        });
        let data = Box::into_raw(session);

        // The subclass owns the Box from registration until WM_NCDESTROY.
        unsafe {
            if SetWindowSubclass(handle, Some(session_message), 1, data as usize) == 0 {
                drop(Box::from_raw(data));
                return Err(io::Error::other("无法监视 Windows 会话事件"));
            }
            if WTSRegisterSessionNotification(handle, NOTIFY_FOR_THIS_SESSION) == 0 {
                return Err(io::Error::last_os_error());
            }
        }
        self.session_registered = true;
        Ok(())
    }

    pub fn take_clear(&self) -> bool {
        self.clear.swap(false, Ordering::AcqRel)
    }

    pub fn toggle_capture(&mut self) -> io::Result<()> {
        let window = self
            .window
            .as_ref()
            .and_then(Weak::upgrade)
            .ok_or_else(|| io::Error::other("窗口尚未就绪"))?;
        let handle = hwnd(&window).ok_or_else(|| io::Error::other("无法获取 Windows 窗口"))?;
        let requested = if matches!(self.capture, Capture::Off) {
            WDA_EXCLUDEFROMCAPTURE
        } else {
            WDA_NONE
        };
        // The handle belongs to this process and stays valid while window is alive.
        unsafe {
            let mut applied = requested;
            if SetWindowDisplayAffinity(handle, requested) == 0 {
                if requested != WDA_EXCLUDEFROMCAPTURE
                    || SetWindowDisplayAffinity(handle, WDA_MONITOR) == 0
                {
                    return Err(io::Error::last_os_error());
                }
                applied = WDA_MONITOR;
            }
            let mut queried = WDA_NONE;
            if GetWindowDisplayAffinity(handle, &mut queried) != 0 {
                applied = queried;
            }
            self.capture = match applied {
                WDA_EXCLUDEFROMCAPTURE => Capture::Excluded,
                WDA_MONITOR => Capture::Monitor,
                _ => Capture::Off,
            };
        }
        Ok(())
    }
}

unsafe extern "system" fn session_message(
    handle: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    // This pointer is registered by Desktop::attach and is owned by this subclass.
    unsafe {
        if message == WM_NCDESTROY {
            RemoveWindowSubclass(handle, Some(session_message), id);
            WTSUnRegisterSessionNotification(handle);
            drop(Box::from_raw(data as *mut Session));
        } else if (message == WM_WTSSESSION_CHANGE && wparam == WTS_SESSION_LOCK as usize)
            || (message == WM_POWERBROADCAST && wparam == PBT_APMSUSPEND as usize)
            || message == WM_QUERYENDSESSION
        {
            let session = &*(data as *const Session);
            session.clear.store(true, Ordering::Release);
            session.wake.wake();
        }
        DefSubclassProc(handle, message, wparam, lparam)
    }
}

pub fn reveal(path: &Path) -> io::Result<()> {
    let path = wide(std::path::absolute(path)?);
    // COM and the shell-allocated item identifier are released on all successful acquisition paths.
    unsafe {
        let initialized = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
        if initialized < 0 {
            return Err(io::Error::from_raw_os_error(initialized));
        }
        let mut item = null_mut();
        let mut result = SHParseDisplayName(path.as_ptr(), null_mut(), &mut item, 0, null_mut());
        if result >= 0 {
            result = SHOpenFolderAndSelectItems(item, 0, null(), 0);
        }
        CoTaskMemFree(item.cast());
        CoUninitialize();
        if result < 0 {
            Err(io::Error::from_raw_os_error(result))
        } else {
            Ok(())
        }
    }
}

const EXTENSIONS: &[&str] = &[
    ".txt", ".text", ".md", ".csv", ".pem", ".env", ".ini", ".yaml", ".yml", ".key", ".json",
    ".crt", ".cer", ".sig", ".csr", ".req", ".conf", ".inf",
];
const APP: &str = r"Software\Classes\Applications\mempad.exe";
const PROG_ID: &str = "Mempad.Text.1";
const PROG_KEY: &str = r"Software\Classes\Mempad.Text.1";

fn verb(ext: &str) -> String {
    format!(r"Software\Classes\SystemFileAssociations\{ext}\shell\Mempad.Open")
}

fn open_with(ext: &str) -> [String; 2] {
    [
        format!(r"Software\Classes\{ext}\OpenWithProgids"),
        format!(
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\{ext}\OpenWithProgids"
        ),
    ]
}

fn wide(value: impl AsRef<OsStr>) -> Vec<u16> {
    value.as_ref().encode_wide().chain([0]).collect()
}

fn status(code: u32) -> io::Result<()> {
    if code == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code as i32))
    }
}

fn missing(code: u32) -> bool {
    matches!(code, ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND)
}

struct KeyHandle(HKEY);

impl Drop for KeyHandle {
    fn drop(&mut self) {
        // Created and owned by set_value or remove_value.
        unsafe { RegCloseKey(self.0) };
    }
}

fn set_value(path: &str, name: Option<&str>, value: impl AsRef<OsStr>) -> io::Result<()> {
    let path = wide(path);
    let name = name.map(wide);
    let value = wide(value);
    let mut handle = null_mut();
    // All string buffers are terminated UTF-16 and live until the APIs return.
    unsafe {
        status(RegCreateKeyExW(
            HKEY_CURRENT_USER,
            path.as_ptr(),
            0,
            null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            null(),
            &mut handle,
            null_mut(),
        ))?;
        let key = KeyHandle(handle);
        status(RegSetValueExW(
            key.0,
            name.as_ref().map_or(null(), |name| name.as_ptr()),
            0,
            REG_SZ,
            value.as_ptr().cast(),
            (value.len() * 2) as u32,
        ))
    }
}

fn remove_value(path: &str) -> io::Result<()> {
    let path = wide(path);
    let name = wide(PROG_ID);
    let mut handle = null_mut();
    // Opens an existing shared key and removes only the Mempad value.
    unsafe {
        let code = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            path.as_ptr(),
            0,
            KEY_SET_VALUE,
            &mut handle,
        );
        if missing(code) {
            return Ok(());
        }
        status(code)?;
        let key = KeyHandle(handle);
        let code = RegDeleteValueW(key.0, name.as_ptr());
        if missing(code) { Ok(()) } else { status(code) }
    }
}

fn remove_key(path: &str) -> io::Result<()> {
    let path = wide(path);
    // The caller supplies the full path of an owned key under HKCU.
    let code = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, path.as_ptr()) };
    if missing(code) { Ok(()) } else { status(code) }
}

fn notify_shell() {
    // No item pointers are needed for a global association change.
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, null(), null()) };
}

pub fn install() -> io::Result<()> {
    let exe = std::env::current_exe()?;
    let mut quoted = OsString::from("\"");
    quoted.push(exe);
    quoted.push("\"");
    let mut command = quoted.clone();
    command.push(" \"%1\"");
    let mut icon = quoted;
    icon.push(",0");
    let result = (|| {
        set_value(APP, Some("FriendlyAppName"), "Mempad")?;
        set_value(PROG_KEY, None, "Mempad 文本文档")?;
        let metadata = format!(r"{PROG_KEY}\Application");
        set_value(&metadata, Some("ApplicationName"), "Mempad")?;
        set_value(&metadata, Some("ApplicationIcon"), &icon)?;
        for path in [APP, PROG_KEY] {
            set_value(&format!(r"{path}\DefaultIcon"), None, &icon)?;
            set_value(&format!(r"{path}\shell\open\command"), None, &command)?;
        }
        for ext in EXTENSIONS {
            set_value(&format!(r"{APP}\SupportedTypes"), Some(ext), "")?;
            let path = verb(ext);
            set_value(&path, None, "使用 Mempad 打开")?;
            set_value(&path, Some("MUIVerb"), "使用 Mempad 打开")?;
            set_value(&path, Some("MultiSelectModel"), "Single")?;
            set_value(&path, Some("Icon"), &icon)?;
            set_value(&format!(r"{path}\command"), None, &command)?;
            for path in open_with(ext) {
                set_value(&path, Some(PROG_ID), "")?;
            }
        }
        Ok(())
    })();
    notify_shell();
    result
}

pub fn uninstall() -> io::Result<()> {
    let mut result = Ok(());
    for ext in EXTENSIONS {
        result = result.and(remove_key(&verb(ext)));
        for path in open_with(ext) {
            result = result.and(remove_value(&path));
        }
    }
    result = result.and(remove_key(APP)).and(remove_key(PROG_KEY));
    notify_shell();
    result
}
