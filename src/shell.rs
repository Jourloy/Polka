//! Everything that goes through Windows itself: copying and deleting files, the clipboard,
//! drives, known folders and change notifications.

use std::{
    ffi::c_void,
    mem::size_of,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
};
use windows::{
    Win32::{
        Foundation::{
            CloseHandle, ERROR_CANCELLED, GlobalFree, HANDLE, HGLOBAL, HWND, POINT, WAIT_OBJECT_0,
        },
        Storage::FileSystem::{
            FILE_NOTIFY_CHANGE_ATTRIBUTES, FILE_NOTIFY_CHANGE_DIR_NAME,
            FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE,
            FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification,
            GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
        },
        System::{
            Com::{
                CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                CoTaskMemFree, CoUninitialize,
            },
            DataExchange::{
                CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard,
                RegisterClipboardFormatW, SetClipboardData,
            },
            Memory::{GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalUnlock},
            Ole::CF_HDROP,
            Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects},
        },
        UI::{
            Shell::{
                DROPFILES, DragQueryFileW, FILEOPERATION_FLAGS, FOF_ALLOWUNDO,
                FOF_RENAMEONCOLLISION, FOF_WANTNUKEWARNING, FOFX_RECYCLEONDELETE, FileOperation,
                HDROP, IFileOperation, IShellItem, KF_FLAG_DEFAULT, SEE_MASK_INVOKEIDLIST,
                SEE_MASK_NOASYNC, SHCreateItemFromParsingName, SHELLEXECUTEINFOW,
                SHGetKnownFolderPath, ShellExecuteExW,
            },
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    },
    core::{GUID, HSTRING, PCWSTR, Result, w},
};

pub enum FileOp {
    Copy {
        from: Vec<PathBuf>,
        to: PathBuf,
    },
    Move {
        from: Vec<PathBuf>,
        to: PathBuf,
    },
    Rename {
        path: PathBuf,
        name: String,
    },
    Recycle(Vec<PathBuf>),
    /// Past the recycle bin; Windows asks for confirmation itself.
    Erase(Vec<PathBuf>),
}

/// Runs an operation the way File Explorer does, with its progress window, conflict questions and
/// elevation prompt. Blocks until the end, so call it from a background thread.
/// `Ok(false)` means the user stopped it.
pub fn run(op: &FileOp, owner: isize) -> Result<bool> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let result = perform(op, HWND(owner as *mut c_void));
        CoUninitialize();
        // "Cancel" in a Windows dialog arrives as an error code.
        const CANCELLED: [u32; 2] = [0x8007_04C7, 0x8027_0000];
        match result {
            Err(error) if CANCELLED.contains(&(error.code().0 as u32)) => Ok(false),
            other => other,
        }
    }
}

unsafe fn perform(op: &FileOp, owner: HWND) -> Result<bool> {
    unsafe {
        let shell: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        shell.SetOwnerWindow(owner)?;
        let mut flags = FOF_ALLOWUNDO;
        match op {
            FileOp::Copy { from, to } => {
                // Pasting next to the original makes "name - copy", as File Explorer does.
                if from.iter().any(|p| p.parent() == Some(to)) {
                    flags |= FOF_RENAMEONCOLLISION;
                }
                for path in from {
                    shell.CopyItem(&item(path)?, &item(to)?, None, None)?;
                }
            }
            FileOp::Move { from, to } => {
                for path in from {
                    shell.MoveItem(&item(path)?, &item(to)?, None, None)?;
                }
            }
            FileOp::Rename { path, name } => {
                shell.RenameItem(&item(path)?, &HSTRING::from(name), None)?;
            }
            FileOp::Recycle(paths) => {
                // Warns when an item does not fit into the recycle bin and would be erased.
                flags |= FOF_WANTNUKEWARNING | FOFX_RECYCLEONDELETE;
                for path in paths {
                    shell.DeleteItem(&item(path)?, None)?;
                }
            }
            FileOp::Erase(paths) => {
                flags = FILEOPERATION_FLAGS(0);
                for path in paths {
                    shell.DeleteItem(&item(path)?, None)?;
                }
            }
        }
        shell.SetOperationFlags(flags)?;
        shell.PerformOperations()?;
        Ok(!shell.GetAnyOperationsAborted()?.as_bool())
    }
}

unsafe fn item(path: &Path) -> Result<IShellItem> {
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None) }
}

/// Opens with the default program.
pub fn open(path: &Path) -> Result<()> {
    execute(&HSTRING::from(path), PCWSTR::null(), None, path.parent())
}

pub fn properties(path: &Path) -> Result<()> {
    execute(&HSTRING::from(path), w!("properties"), None, None)
}

pub fn show_in_explorer(path: &Path) -> Result<()> {
    let arguments = HSTRING::from(format!("/select,\"{}\"", path.display()));
    execute(
        &HSTRING::from("explorer.exe"),
        PCWSTR::null(),
        Some(&arguments),
        None,
    )
}

/// Must not run on the window's thread: the shell handles window messages while it works, and the
/// window would be entered a second time.
fn execute(
    file: &HSTRING,
    verb: PCWSTR,
    arguments: Option<&HSTRING>,
    folder: Option<&Path>,
) -> Result<()> {
    let folder = folder.map(HSTRING::from);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_INVOKEIDLIST | SEE_MASK_NOASYNC,
        lpVerb: verb,
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: arguments.map_or(PCWSTR::null(), |a| PCWSTR(a.as_ptr())),
        lpDirectory: folder
            .as_ref()
            .map_or(PCWSTR::null(), |f| PCWSTR(f.as_ptr())),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        match ShellExecuteExW(&mut info) {
            // Declined in a window of Windows itself, so there is nothing to report.
            Err(error) if error.code() == ERROR_CANCELLED.to_hresult() => Ok(()),
            result => result,
        }
    }
}

// Clipboard: the same formats File Explorer uses, so files can be copied between the two.

const DROPEFFECT_COPY: u32 = 1;
const DROPEFFECT_MOVE: u32 = 2;

struct Clipboard;

impl Clipboard {
    fn open() -> Result<Self> {
        unsafe { OpenClipboard(None)? };
        Ok(Self)
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        let _ = unsafe { CloseClipboard() };
    }
}

fn effect_format() -> u32 {
    unsafe { RegisterClipboardFormatW(w!("Preferred DropEffect")) }
}

pub fn put_files(paths: &[PathBuf], cut: bool) -> Result<()> {
    let mut names: Vec<u16> = Vec::new();
    for path in paths {
        names.extend(HSTRING::from(path.as_path()).iter());
        names.push(0);
    }
    names.push(0);
    let header = DROPFILES {
        pFiles: size_of::<DROPFILES>() as u32,
        pt: POINT::default(),
        fNC: false.into(),
        fWide: true.into(),
    };
    let effect = if cut {
        DROPEFFECT_MOVE
    } else {
        DROPEFFECT_COPY
    };
    let _clipboard = Clipboard::open()?;
    unsafe {
        EmptyClipboard()?;
        let mut bytes = bytes_of(&header).to_vec();
        bytes.extend(names.iter().flat_map(|unit| unit.to_le_bytes()));
        put(CF_HDROP.0 as u32, &bytes)?;
        put(effect_format(), &effect.to_le_bytes())
    }
}

fn bytes_of<T>(value: &T) -> &[u8] {
    unsafe { std::slice::from_raw_parts((value as *const T).cast(), size_of::<T>()) }
}

unsafe fn put(format: u32, bytes: &[u8]) -> Result<()> {
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, bytes.len())?;
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), GlobalLock(memory).cast(), bytes.len());
        // Reports an "error" when the lock count reaches zero, which is the expected outcome.
        let _ = GlobalUnlock(memory);
        // The clipboard owns the memory only after success.
        if let Err(error) = SetClipboardData(format, Some(HANDLE(memory.0))) {
            let _ = GlobalFree(Some(memory));
            return Err(error);
        }
        Ok(())
    }
}

/// The files on the clipboard and whether they were cut.
pub fn take_files() -> Option<(Vec<PathBuf>, bool)> {
    let _clipboard = Clipboard::open().ok()?;
    unsafe {
        let drop = HDROP(GetClipboardData(CF_HDROP.0 as u32).ok()?.0);
        let count = DragQueryFileW(drop, u32::MAX, None);
        let paths = (0..count)
            .map(|i| {
                let mut name = vec![0; DragQueryFileW(drop, i, None) as usize + 1];
                let length = DragQueryFileW(drop, i, Some(&mut name)) as usize;
                PathBuf::from(String::from_utf16_lossy(&name[..length]))
            })
            .collect();
        let cut = GetClipboardData(effect_format()).is_ok_and(|handle| {
            let memory = HGLOBAL(handle.0);
            let effect = GlobalLock(memory).cast::<u32>();
            let cut = !effect.is_null() && effect.read_unaligned() & DROPEFFECT_MOVE != 0;
            let _ = GlobalUnlock(memory);
            cut
        });
        Some((paths, cut))
    }
}

pub fn clear_clipboard() {
    if let Ok(_clipboard) = Clipboard::open() {
        let _ = unsafe { EmptyClipboard() };
    }
}

#[derive(Clone, Debug)]
pub struct Drive {
    pub path: PathBuf,
    pub name: String,
    pub total: u64,
    pub free: u64,
}

/// Can wait for a sleeping disk or a network drive, so call it from a background thread.
pub fn drives() -> Vec<Drive> {
    const DRIVE_CDROM: u32 = 5;
    let present = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| present & (1 << i) != 0)
        .filter_map(|i| {
            let letter = (b'A' + i) as char;
            let root = HSTRING::from(format!("{letter}:\\"));
            let (mut total, mut free) = (0, 0);
            unsafe { GetDiskFreeSpaceExW(&root, None, Some(&mut total), Some(&mut free)) }.ok()?;
            if unsafe { GetDriveTypeW(&root) } == DRIVE_CDROM {
                return None;
            }
            let mut label = [0; 64];
            let _ =
                unsafe { GetVolumeInformationW(&root, Some(&mut label), None, None, None, None) };
            let length = label.iter().position(|c| *c == 0).unwrap_or(0);
            let label = String::from_utf16_lossy(&label[..length]);
            Some(Drive {
                path: PathBuf::from(format!("{letter}:\\")),
                name: if label.is_empty() {
                    format!("Диск {letter}")
                } else {
                    format!("{label} ({letter}:)")
                },
                total,
                free,
            })
        })
        .collect()
}

pub fn known_folder(id: &GUID) -> Option<PathBuf> {
    unsafe {
        let text = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let path = text.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(text.0 as *const c_void));
        path
    }
}

/// Raises `changed` when something in the folder itself is created, removed, renamed or written.
pub struct Watch {
    pub changed: Arc<AtomicBool>,
    stop: isize,
}

impl Watch {
    pub fn start(dir: &Path) -> Option<Self> {
        let changed = Arc::new(AtomicBool::new(false));
        let filter = FILE_NOTIFY_CHANGE_FILE_NAME
            | FILE_NOTIFY_CHANGE_DIR_NAME
            | FILE_NOTIFY_CHANGE_ATTRIBUTES
            | FILE_NOTIFY_CHANGE_SIZE
            | FILE_NOTIFY_CHANGE_LAST_WRITE;
        let (stop, notice) = unsafe {
            let notice = FindFirstChangeNotificationW(&HSTRING::from(dir), false, filter).ok()?;
            (
                CreateEventW(None, true, false, None).ok()?.0 as isize,
                notice.0 as isize,
            )
        };
        let flag = changed.clone();
        std::thread::spawn(move || unsafe {
            let handles = [HANDLE(stop as *mut c_void), HANDLE(notice as *mut c_void)];
            while WaitForMultipleObjects(&handles, false, INFINITE).0 == WAIT_OBJECT_0.0 + 1 {
                flag.store(true, Relaxed);
                if FindNextChangeNotification(handles[1]).is_err() {
                    WaitForMultipleObjects(&handles[..1], false, INFINITE);
                    break;
                }
            }
            let _ = FindCloseChangeNotification(handles[1]);
            let _ = CloseHandle(handles[0]);
        });
        Some(Self { changed, stop })
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // The thread closes both handles after it wakes up.
        let _ = unsafe { SetEvent(HANDLE(self.stop as *mut c_void)) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_renames_and_moves() {
        let root = std::env::temp_dir().join(format!("polka-shell-{}", std::process::id()));
        let (a, b) = (root.join("a"), root.join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(a.join("файл.txt"), "text").unwrap();

        let watch = Watch::start(&b).unwrap();
        let copy = FileOp::Copy {
            from: vec![a.join("файл.txt")],
            to: b.clone(),
        };
        assert!(run(&copy, 0).unwrap());
        assert!(a.join("файл.txt").exists() && b.join("файл.txt").exists());
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(watch.changed.load(Relaxed));

        let rename = FileOp::Rename {
            path: b.join("файл.txt"),
            name: "new.txt".into(),
        };
        assert!(run(&rename, 0).unwrap());
        assert!(
            run(
                &FileOp::Move {
                    from: vec![b.join("new.txt")],
                    to: a.clone()
                },
                0
            )
            .unwrap()
        );
        assert!(a.join("new.txt").exists() && !b.join("new.txt").exists());
        drop(watch);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[ignore = "leaves a file in the recycle bin"]
    fn recycles() {
        let file = std::env::temp_dir().join(format!("polka-recycle-{}.txt", std::process::id()));
        std::fs::write(&file, "text").unwrap();
        assert!(run(&FileOp::Recycle(vec![file.clone()]), 0).unwrap());
        assert!(!file.exists());
    }

    #[test]
    fn finds_drives_and_folders() {
        assert!(
            drives()
                .iter()
                .any(|d| d.path == Path::new(r"C:\") && d.total > d.free)
        );
        assert!(known_folder(&windows::Win32::UI::Shell::FOLDERID_Downloads).is_some());
    }
}
