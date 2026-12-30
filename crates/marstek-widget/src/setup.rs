//! Installation for the current user, without administrator rights.

use std::{
    env,
    error::Error,
    fs, io,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::Duration,
};

use marstek_core::texts::{Texts, fill};
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0},
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, IPersistFile},
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
            },
            Threading::{
                CREATE_NO_WINDOW, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
                PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, QueryFullProcessImageNameW, TerminateProcess,
                WaitForSingleObject,
            },
        },
        UI::Shell::{FOLDERID_Programs, IShellLinkW, KF_FLAG_DEFAULT, SHGetKnownFolderPath, ShellLink},
    },
    core::{HSTRING, Interface, PWSTR},
};
use windows_registry::CURRENT_USER;

use crate::{
    card, dialogs,
    options::{self, Action},
    system,
};

/// Version of this program.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

const PROGRAM: &str = "MarstekWidget";
const PRODUCT: &str = "Marstek Widget";
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\MarstekWidget";
const COPY_ATTEMPTS: u32 = 10;
const COPY_RETRY_DELAY: Duration = Duration::from_millis(500);
const EXIT_TIMEOUT_MS: u32 = 5000;

type SetupResult<T = ()> = Result<T, Box<dyn Error>>;

/// Installs or removes the program and tells the user if something goes wrong.
pub fn run(action: &Action, texts: &Texts) {
    let result = match action {
        Action::Setup if !is_confirmed(texts) => return,
        Action::Uninstall if !dialogs::confirm(None, texts.setup_remove_confirm, true) => return,
        Action::Uninstall => uninstall(),
        Action::Setup | Action::Install | Action::Run(_) => install(texts),
    };
    if let Err(error) = result {
        log::error!("Setup failed: {error}");
        dialogs::error(&fill(texts.setup_failed, &[&error.to_string()]));
    }
}

/// An older version is replaced without questions.
fn is_confirmed(texts: &Texts) -> bool {
    let Ok(installed) = executable().map(|path| path.exists().then(installed_version)) else {
        return true;
    };
    match installed {
        None => dialogs::confirm(None, texts.setup_confirm, true),
        Some(installed) if parse_version(&installed) < parse_version(VERSION) => true,
        Some(installed) => dialogs::confirm(None, &fill(texts.setup_replace_confirm, &[&installed, VERSION]), true),
    }
}

fn install(texts: &Texts) -> SetupResult {
    let source = env::current_exe()?;
    let target = executable()?;
    let is_update = target.exists();
    stop_installed(&target);
    fs::create_dir_all(target.parent().ok_or("the folder is unknown")?)?;
    copy(&source, &target)?;
    create_shortcut(&target, texts)?;
    register(&target)?;
    // An update keeps the choice of the user.
    if !is_update || system::starts_with_windows() {
        system::set_start_with_windows(Some(&target))?;
    }
    delete_files_of_version_2();
    let mut command = Command::new(&target);
    if is_update {
        command.arg(options::UPDATED);
    }
    command.spawn()?;
    Ok(())
}

fn uninstall() -> SetupResult {
    let target = executable()?;
    stop_installed(&target);
    system::set_start_with_windows(None)?;
    card::unregister();
    for result in [fs::remove_file(shortcut()?), remove_registration()] {
        if let Err(error) = result {
            log::info!("Something was already removed: {error}");
        }
    }
    delete_files_of_version_2();
    // The program cannot delete its own file while it is running, so another one does it after a pause.
    let folder = target.parent().ok_or("the folder is unknown")?;
    let command = format!(
        "/c ping -n 3 127.0.0.1 >nul & del \"{}\" & rmdir \"{}\"",
        target.display(),
        folder.display()
    );
    Command::new("cmd.exe")
        .raw_arg(command)
        .creation_flags(CREATE_NO_WINDOW.0)
        .current_dir(env::temp_dir()) // a folder in use cannot be deleted
        .spawn()?;
    Ok(())
}

fn executable() -> SetupResult<PathBuf> {
    let programs = PathBuf::from(env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA is not set")?);
    Ok(programs.join("Programs").join(PROGRAM).join(format!("{PROGRAM}.exe")))
}

fn shortcut() -> SetupResult<PathBuf> {
    // SAFETY: Windows allocates the text, and it is released after it has been copied.
    let folder = unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_Programs, KF_FLAG_DEFAULT, None)?;
        let folder = path.to_string();
        CoTaskMemFree(Some(path.0.cast()));
        folder?
    };
    Ok(PathBuf::from(folder).join(format!("{PRODUCT}.lnk")))
}

fn installed_version() -> String {
    CURRENT_USER
        .open(UNINSTALL_KEY)
        .and_then(|key| key.get_string("DisplayVersion"))
        .unwrap_or_default()
}

fn parse_version(version: &str) -> [u32; 3] {
    let mut parts = version.split('.').map(|part| part.parse().unwrap_or(0));
    std::array::from_fn(|_| parts.next().unwrap_or(0))
}

/// The file may stay in use for a moment after the program has closed.
fn copy(source: &Path, target: &Path) -> io::Result<()> {
    if source == target {
        return Ok(());
    }
    let mut attempt = 1;
    loop {
        match fs::copy(source, target) {
            Ok(_) => return Ok(()),
            Err(error) if attempt >= COPY_ATTEMPTS => return Err(error),
            Err(_) => {
                attempt += 1;
                thread::sleep(COPY_RETRY_DELAY);
            }
        }
    }
}

fn create_shortcut(target: &Path, texts: &Texts) -> SetupResult {
    // SAFETY: all texts live until the calls return.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(target))?;
        link.SetDescription(&HSTRING::from(texts.app_description))?;
        link.cast::<IPersistFile>()?
            .Save(&HSTRING::from(shortcut()?.as_path()), true)?;
    }
    Ok(())
}

fn register(target: &Path) -> SetupResult {
    let key = CURRENT_USER.create(UNINSTALL_KEY)?;
    let path = target.display().to_string();
    let folder = target
        .parent()
        .map(|folder| folder.display().to_string())
        .unwrap_or_default();
    key.set_string("DisplayName", PRODUCT)?;
    key.set_string("DisplayVersion", VERSION)?;
    key.set_string("DisplayIcon", &path)?;
    key.set_string("InstallLocation", &folder)?;
    key.set_string("UninstallString", format!("\"{path}\" {}", options::UNINSTALL))?;
    key.set_u32("NoModify", 1)?;
    key.set_u32("NoRepair", 1)?;
    Ok(())
}

fn remove_registration() -> io::Result<()> {
    CURRENT_USER.remove_tree(UNINSTALL_KEY).map_err(io::Error::other)
}

/// Version 2 unpacked its libraries into the temporary folder, about 200 MB.
fn delete_files_of_version_2() {
    let Ok(folders) = fs::read_dir(env::temp_dir().join(".net")) else {
        return;
    };
    for folder in folders
        .flatten()
        .filter(|folder| folder.file_name().to_string_lossy().starts_with(PROGRAM))
    {
        if let Err(error) = fs::remove_dir_all(folder.path()) {
            log::info!("Files of the previous version are still in use: {error}");
        }
    }
}

/// Closes the installed copy. Other copies, for example with test data, are not touched.
fn stop_installed(target: &Path) {
    for id in processes() {
        if let Some(process) =
            Process::open(id).filter(|process| process.path().is_some_and(|path| is_same(&path, target)))
        {
            process.stop();
        }
    }
}

fn is_same(left: &Path, right: &Path) -> bool {
    left.to_string_lossy().eq_ignore_ascii_case(&right.to_string_lossy())
}

/// Ids of other running copies of this program.
fn processes() -> Vec<u32> {
    let mut found = Vec::new();
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    // SAFETY: the structure lives until the calls return, and the snapshot is closed at the end.
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return found;
        };
        let mut next = Process32FirstW(snapshot, &raw mut entry);
        while next.is_ok() {
            let length = entry
                .szExeFile
                .iter()
                .position(|character| *character == 0)
                .unwrap_or(0);
            let name = String::from_utf16_lossy(&entry.szExeFile[..length]);
            if name.eq_ignore_ascii_case(&format!("{PROGRAM}.exe")) && entry.th32ProcessID != std::process::id() {
                found.push(entry.th32ProcessID);
            }
            next = Process32NextW(snapshot, &raw mut entry);
        }
        let _ = CloseHandle(snapshot);
    }
    found
}

/// Another program that is running.
struct Process(HANDLE);

impl Process {
    fn open(id: u32) -> Option<Self> {
        let rights = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE | PROCESS_SYNCHRONIZE;
        // SAFETY: the handle is closed in `drop`. A program of another user gives an error.
        unsafe { OpenProcess(rights, false, id) }.ok().map(Self)
    }

    fn path(&self) -> Option<PathBuf> {
        let mut buffer = [0; 1024];
        let mut length = buffer.len() as u32;
        // SAFETY: the length of the buffer is passed together with it.
        unsafe { QueryFullProcessImageNameW(self.0, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &raw mut length) }
            .ok()?;
        Some(PathBuf::from(String::from_utf16_lossy(&buffer[..length as usize])))
    }

    fn stop(&self) {
        // SAFETY: the handle is open.
        let is_closed = unsafe {
            TerminateProcess(self.0, 0).is_ok() && WaitForSingleObject(self.0, EXIT_TIMEOUT_MS) == WAIT_OBJECT_0
        };
        if !is_closed {
            log::warn!("The running widget is closing slowly");
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: the handle was opened in `open`.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_compared_as_numbers() {
        assert!(parse_version("2.0.0") < parse_version("3.0"));
        assert!(parse_version("2.10.0") > parse_version("2.9.9"));
        assert_eq!(parse_version(""), [0, 0, 0]);
        assert_eq!(parse_version("3.0.0.0"), [3, 0, 0]);
    }
}
