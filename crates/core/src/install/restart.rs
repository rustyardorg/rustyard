use super::{Result, bail};
use std::path::PathBuf;

/// An application that was updated while its old version was open.
#[derive(Debug, Clone)]
pub struct StillRunning {
    pub id: String,
    pub name: String,
    pub old: String,
    pub new: String,
    /// The program of the old version, when it runs from a copy of its own.
    pub copy: Option<PathBuf>,
    /// Closing it takes administrator rights.
    pub admin: bool,
    pub(super) programs: Vec<Program>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Closed {
    Yes,
    /// The person said no to the question for administrator rights.
    Declined,
    /// A window stays open, such as one that asks to save.
    Asking,
}

impl StillRunning {
    pub fn new(id: &str, name: &str, old: &str, new: &str) -> StillRunning {
        StillRunning {
            id: id.into(),
            name: name.into(),
            old: old.into(),
            new: new.into(),
            copy: None,
            admin: false,
            programs: Vec::new(),
        }
    }

    pub fn note(&self) -> String {
        let StillRunning { name, old, new, .. } = self;
        match &self.copy {
            Some(path) => format!(
                "{name} {old} is still running from a copy that Rustyard does not update: {}. Quit it and open {name} from Rustyard. If it still says {old}, look in its settings for a way to update that copy.",
                path.display()
            ),
            None => format!("{name} {old} is still running. Quit it and open it again to use {new}."),
        }
    }

    /// Close the old version. On Windows, a program with open windows is asked
    /// to close and is never forced while one stays open, unless it runs as
    /// administrator. Elsewhere it is told to end and is never forced.
    pub fn close(&self) -> Result<Closed> {
        close(&self.programs)
    }
}

#[cfg(not(any(unix, windows)))]
pub(super) use nowhere::*;
#[cfg(unix)]
pub(super) use on_unix::*;
#[cfg(windows)]
pub(super) use on_windows::*;

#[cfg(not(any(unix, windows)))]
mod nowhere {
    use super::{Closed, Result};

    #[derive(Debug, Clone)]
    pub struct Program;

    impl Program {
        pub fn hold(_: u32) -> Option<Program> {
            None
        }

        pub fn needs_admin(&self) -> bool {
            false
        }
    }

    pub fn close(_: &[Program]) -> Result<Closed> {
        Ok(Closed::Yes)
    }
}

#[cfg(unix)]
mod on_unix {
    use super::{Closed, Result, bail};
    use std::time::{Duration, Instant};

    const TO_ANSWER: Duration = Duration::from_secs(8);
    const PAUSE: Duration = Duration::from_millis(100);

    // EXTERNAL: a process ID can go to a new program, so the time it started tells them apart.
    #[derive(Debug, Clone)]
    pub struct Program {
        pid: i32,
        started: u64,
    }

    impl Program {
        pub fn hold(pid: u32) -> Option<Program> {
            let pid = i32::try_from(pid).ok().filter(|pid| *pid > 1)?;
            Some(Program {
                pid,
                started: started(pid)?,
            })
        }

        fn runs(&self) -> bool {
            started(self.pid) == Some(self.started)
        }

        fn signal(&self, signal: libc::c_int) -> bool {
            // SAFETY: the call takes no pointers, and `pid` is one program, never a group.
            unsafe { libc::kill(self.pid, signal) == 0 }
        }

        pub fn needs_admin(&self) -> bool {
            self.runs() && !self.signal(0)
        }
    }

    #[cfg(target_os = "macos")]
    fn started(pid: i32) -> Option<u64> {
        // SAFETY: the structure holds only numbers, for which zeros are valid.
        let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
        let size = size_of::<libc::proc_bsdinfo>() as libc::c_int;
        // SAFETY: `info` has `size` bytes to write to.
        let read = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size) };
        (read == size && info.pbi_status != libc::SZOMB)
            .then(|| info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec)
    }

    #[cfg(not(target_os = "macos"))]
    fn started(pid: i32) -> Option<u64> {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        let fields: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
        let (state, threads, started) = (fields.first()?, fields.get(17)?, fields.get(19)?);
        // EXTERNAL: Linux shows a program as ended when its main thread is, while its other threads still run.
        if matches!(*state, "Z" | "X") && matches!(*threads, "0" | "1") {
            return None;
        }
        started.parse().ok()
    }

    pub fn close(programs: &[Program]) -> Result<Closed> {
        let open: Vec<&Program> = programs.iter().filter(|p| p.runs()).collect();
        if open.iter().any(|p| p.needs_admin()) {
            bail!("another user or an administrator opened it, so close it there.");
        }
        for p in &open {
            p.signal(libc::SIGTERM);
        }
        let until = Instant::now() + TO_ANSWER;
        while open.iter().any(|p| p.runs()) {
            if Instant::now() >= until {
                return Ok(Closed::Asking);
            }
            std::thread::sleep(PAUSE);
        }
        Ok(Closed::Yes)
    }
}

#[cfg(windows)]
mod on_windows {
    use super::{Closed, Result, bail};
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::sync::Arc;
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::{
        ERROR_CANCELLED, HANDLE, HWND, LPARAM, STILL_ACTIVE, WAIT_OBJECT_0, WAIT_TIMEOUT, WPARAM,
    };
    use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
    use windows::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_ACCESS_RIGHTS, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
        PROCESS_TERMINATE, TerminateProcess, WaitForSingleObject,
    };
    use windows::Win32::UI::Shell::{SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, SW_HIDE, WM_CLOSE,
    };
    use windows::core::{BOOL, HSTRING, PCWSTR, w};

    const TO_ANSWER: Duration = Duration::from_secs(8);
    const TO_FINISH: Duration = Duration::from_secs(3);
    const PAUSE: Duration = Duration::from_millis(100);

    // EXTERNAL: Windows gives a process ID to no other program while a handle to the first one is open.
    #[derive(Debug, Clone)]
    pub struct Program {
        pid: u32,
        handle: Arc<OwnedHandle>,
    }

    fn open(pid: u32, access: PROCESS_ACCESS_RIGHTS) -> Option<OwnedHandle> {
        // SAFETY: the handle that comes back is owned by nothing else.
        unsafe { Some(OwnedHandle::from_raw_handle(OpenProcess(access, false, pid).ok()?.0)) }
    }

    impl Program {
        pub fn hold(pid: u32) -> Option<Program> {
            let handle = open(pid, PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE)
                .or_else(|| open(pid, PROCESS_QUERY_LIMITED_INFORMATION))?;
            Some(Program {
                pid,
                handle: Arc::new(handle),
            })
        }

        fn runs(&self) -> bool {
            let handle = HANDLE(self.handle.as_raw_handle());
            // SAFETY: `handle` is open for as long as `self`.
            match unsafe { WaitForSingleObject(handle, 0) } {
                WAIT_OBJECT_0 => return false,
                WAIT_TIMEOUT => return true,
                _ => {}
            }
            let mut code = 0;
            // SAFETY: as above.
            let read = unsafe { GetExitCodeProcess(handle, &mut code) };
            read.is_ok() && code == STILL_ACTIVE.0 as u32
        }

        pub fn needs_admin(&self) -> bool {
            self.runs() && open(self.pid, PROCESS_TERMINATE).is_none()
        }

        fn end(&self) {
            if let Some(handle) = open(self.pid, PROCESS_TERMINATE) {
                // SAFETY: the handle is open, and the process ID is still that of this program.
                let _ = unsafe { TerminateProcess(HANDLE(handle.as_raw_handle()), 0) };
            }
        }

        fn windows(&self) -> Vec<HWND> {
            unsafe extern "system" fn add(window: HWND, found: LPARAM) -> BOOL {
                // SAFETY: `found` is the list that `windows` passes, which outlives the call.
                let (pid, found) = unsafe { &mut *(found.0 as *mut (u32, Vec<HWND>)) };
                let mut owner = 0;
                // SAFETY: Windows passes a window, and `owner` is ours.
                unsafe { GetWindowThreadProcessId(window, Some(&mut owner)) };
                // SAFETY: as above.
                if owner == *pid && unsafe { IsWindowVisible(window) }.as_bool() {
                    found.push(window);
                }
                true.into()
            }
            let mut found = (self.pid, Vec::new());
            // SAFETY: `add` runs only during the call, while `found` lives.
            let _ = unsafe { EnumWindows(Some(add), LPARAM(&raw mut found as isize)) };
            found.1
        }
    }

    fn wait(programs: &[&Program], time: Duration) -> bool {
        let until = Instant::now() + time;
        while programs.iter().any(|p| p.runs()) {
            if Instant::now() >= until {
                return false;
            }
            std::thread::sleep(PAUSE);
        }
        true
    }

    pub fn close(programs: &[Program]) -> Result<Closed> {
        let (admin, own): (Vec<&Program>, Vec<&Program>) =
            programs.iter().filter(|p| p.runs()).partition(|p| p.needs_admin());
        if !admin.is_empty() && !end_as_admin(&admin)? {
            return Ok(Closed::Declined);
        }
        let mut asked = false;
        for window in own.iter().flat_map(|p| p.windows()) {
            // SAFETY: a window that is gone by now makes the call fail, and nothing more.
            asked |= unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) }.is_ok();
        }
        if asked {
            let until = Instant::now() + TO_ANSWER;
            while own.iter().any(|p| p.runs() && !p.windows().is_empty()) {
                if Instant::now() >= until {
                    return Ok(Closed::Asking);
                }
                std::thread::sleep(PAUSE);
            }
            wait(&own, TO_FINISH);
            if own.iter().any(|p| p.runs() && !p.windows().is_empty()) {
                return Ok(Closed::Asking);
            }
        }
        for p in own.iter().filter(|p| p.runs()) {
            p.end();
        }
        let all: Vec<&Program> = admin.into_iter().chain(own).collect();
        if !wait(&all, TO_ANSWER) {
            bail!("Windows could not close it.");
        }
        Ok(Closed::Yes)
    }

    fn end_as_admin(programs: &[&Program]) -> Result<bool> {
        let mut folder = [0u16; 260];
        // SAFETY: the call gets the whole buffer.
        let length = unsafe { GetSystemDirectoryW(Some(&mut folder)) } as usize;
        let Some(folder) = folder.get(..length).filter(|f| !f.is_empty()) else {
            bail!("Windows did not say where its own programs are.");
        };
        let program = HSTRING::from(format!(r"{}\taskkill.exe", String::from_utf16_lossy(folder)));
        let pids: Vec<String> = programs.iter().map(|p| format!("/PID {}", p.pid)).collect();
        let arguments = HSTRING::from(format!("/F {}", pids.join(" ")));
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOASYNC,
            lpVerb: w!("runas"),
            lpFile: PCWSTR(program.as_ptr()),
            lpParameters: PCWSTR(arguments.as_ptr()),
            nShow: SW_HIDE.0,
            ..Default::default()
        };
        // SAFETY: every string in `info` outlives the call.
        match unsafe { ShellExecuteExW(&mut info) } {
            Ok(()) => Ok(true),
            Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => Ok(false),
            Err(e) => bail!("Windows could not ask for administrator rights: {}", e.message()),
        }
    }
}
