//! Reading a folder: entries, their kinds, natural order, dates and sizes as text.

use std::{
    cmp::Ordering,
    collections::HashSet,
    io,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
};
use windows::{
    Win32::{
        Foundation::{FILETIME, SYSTEMTIME},
        Storage::FileSystem::{FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_SYSTEM},
        System::{
            SystemInformation::GetLocalTime,
            Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime},
        },
        UI::Shell::StrCmpLogicalW,
    },
    core::HSTRING,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Folder,
    Image,
    Video,
    Audio,
    Archive,
    Document,
    Code,
    App,
    Other,
}

impl Kind {
    pub fn of(path: &Path) -> Self {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        match ext.as_str() {
            "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "tif" | "tiff" | "heic" | "heif"
            | "avif" | "svg" | "ico" | "dng" | "cr2" | "nef" | "arw" => Self::Image,
            "mp4" | "mov" | "mkv" | "webm" | "avi" | "wmv" | "m4v" | "mpg" | "mpeg" | "3gp" => {
                Self::Video
            }
            "mp3" | "wav" | "flac" | "m4a" | "aac" | "ogg" | "opus" | "wma" => Self::Audio,
            "zip" | "rar" | "7z" | "tar" | "gz" | "xz" | "zst" | "bz2" | "iso" | "cab" => {
                Self::Archive
            }
            "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "rtf" | "epub" => {
                Self::Document
            }
            "txt" | "md" | "log" | "csv" | "json" | "toml" | "yaml" | "yml" | "xml" | "ini"
            | "cfg" | "rs" | "js" | "mjs" | "ts" | "tsx" | "jsx" | "py" | "cs" | "c" | "h"
            | "cpp" | "hpp" | "go" | "java" | "kt" | "gd" | "lua" | "luau" | "html" | "css"
            | "sh" | "ps1" | "bat" | "cmd" | "sql" | "tscn" | "tres" => Self::Code,
            "exe" | "msi" | "dll" | "lnk" | "appx" | "msix" => Self::App,
            _ => Self::Other,
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Folder => "folder",
            Self::Image => "image",
            Self::Video => "video-clip",
            Self::Audio => "music",
            Self::Archive => "archive",
            Self::Document => "document",
            Self::Code => "code",
            Self::App => "app",
            Self::Other => "file",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Folder => "Папка",
            Self::Image => "Изображение",
            Self::Video => "Видео",
            Self::Audio => "Аудио",
            Self::Archive => "Архив",
            Self::Document => "Документ",
            Self::Code => "Текст",
            Self::App => "Программа",
            Self::Other => "Файл",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub kind: Kind,
    /// Own length of a file. Folder sizes come from `sizes`.
    pub len: u64,
    /// Last write, FILETIME ticks.
    pub modified: u64,
    /// The folder can be rebuilt from what lies next to it (`node_modules`, `target`).
    pub rebuildable: bool,
    /// Hidden or system, as Explorer sees it.
    pub hidden: bool,
    sort_name: HSTRING,
}

impl Entry {
    pub fn is_dir(&self) -> bool {
        self.kind == Kind::Folder
    }

    /// The order File Explorer uses: "file 2" comes before "file 10".
    pub fn cmp_name(&self, other: &Self) -> Ordering {
        unsafe { StrCmpLogicalW(&self.sort_name, &other.sort_name) }.cmp(&0)
    }
}

pub fn list(dir: &Path) -> io::Result<Vec<Entry>> {
    let mut entries = Vec::new();
    for item in std::fs::read_dir(dir)? {
        let Ok(item) = item else { continue };
        // On Windows both calls answer from the directory record, without opening the file.
        let Ok(meta) = item.metadata() else { continue };
        let attributes = meta.file_attributes();
        let path = item.path();
        let name = item.file_name().to_string_lossy().into_owned();
        // A junction or a folder symlink opens like a folder but is not a directory for std.
        const DIRECTORY: u32 = 0x10;
        let kind = if attributes & DIRECTORY != 0 {
            Kind::Folder
        } else {
            Kind::of(&path)
        };
        entries.push(Entry {
            sort_name: HSTRING::from(name.as_str()),
            name,
            path,
            kind,
            len: if kind == Kind::Folder { 0 } else { meta.len() },
            modified: meta.last_write_time(),
            hidden: attributes & (FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0) != 0,
            rebuildable: false,
        });
    }
    let names: HashSet<String> = entries.iter().map(|e| e.name.to_lowercase()).collect();
    for entry in &mut entries {
        entry.rebuildable = entry.is_dir() && is_rebuildable(&entry.name, &names);
    }
    Ok(entries)
}

/// A typed path in the form the disk uses: `d:/games` becomes `D:\Games`. Marks are looked up by
/// path, so two spellings of one folder must not differ.
pub fn tidy(path: &Path) -> PathBuf {
    let full = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let text = |p: &Path| p.to_string_lossy().trim_end_matches('\\').to_lowercase();
    // The real path is taken only for its letter case; links stay as they were typed.
    std::fs::canonicalize(&full)
        .ok()
        .and_then(|real| Some(PathBuf::from(real.to_str()?.strip_prefix(r"\\?\")?)))
        .filter(|real| text(real) == text(&full))
        .unwrap_or(full)
}

/// Ambiguous names count only next to the project file that proves what they are.
fn is_rebuildable(name: &str, siblings: &HashSet<String>) -> bool {
    let has = |file: &str| siblings.contains(file);
    match name.to_lowercase().as_str() {
        "node_modules" | "__pycache__" | ".pytest_cache" | ".next" | ".turbo" | ".nuxt" => true,
        "target" => has("cargo.toml"),
        "library" | "temp" => has("assets") && has("projectsettings"),
        ".godot" => has("project.godot"),
        "deriveddatacache" | "intermediate" => siblings.iter().any(|s| s.ends_with(".uproject")),
        _ => false,
    }
}

pub fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["Б", "КБ", "МБ", "ГБ", "ТБ"];
    let mut value = bytes as f64;
    let mut unit = 0;
    // 1023.95 would print as "1024,0", so it moves to the next unit too.
    while value >= 1023.95 && unit + 1 < UNITS.len() {
        value /= 1024.;
        unit += 1;
    }
    if unit == 0 || value >= 99.95 {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit]).replace('.', ",")
    }
}

/// `plural(3, ["файл", "файла", "файлов"])` gives "3 файла".
pub fn plural(n: usize, forms: [&str; 3]) -> String {
    let form = match (n % 10, n % 100) {
        (_, 11..=14) => 2,
        (1, _) => 0,
        (2..=4, _) => 1,
        _ => 2,
    };
    format!("{n} {}", forms[form])
}

pub fn count_label(dirs: usize, files: usize) -> String {
    format!(
        "{} · {}",
        plural(dirs, ["папка", "папки", "папок"]),
        plural(files, ["файл", "файла", "файлов"])
    )
}

pub fn format_date(ticks: u64) -> String {
    const MONTHS: [&str; 12] = [
        "янв", "фев", "мар", "апр", "мая", "июн", "июл", "авг", "сен", "окт", "ноя", "дек",
    ];
    let file_time = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    let now = unsafe {
        if FileTimeToSystemTime(&file_time, &mut utc).is_err()
            || SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).is_err()
        {
            return String::new();
        }
        GetLocalTime()
    };
    let month = MONTHS[(local.wMonth as usize).clamp(1, 12) - 1];
    if local.wYear != now.wYear {
        format!("{} {month} {}", local.wDay, local.wYear)
    } else if (local.wMonth, local.wDay) == (now.wMonth, now.wDay) {
        format!("сегодня, {:02}:{:02}", local.wHour, local.wMinute)
    } else {
        format!(
            "{} {month}, {:02}:{:02}",
            local.wDay, local.wHour, local.wMinute
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_paths_take_the_spelling_of_the_disk() {
        assert_eq!(
            tidy(Path::new("c:/windows/SYSTEM32/")),
            Path::new(r"C:\Windows\System32")
        );
        assert_eq!(tidy(Path::new("c:/")), Path::new(r"C:\"));
        assert_eq!(
            tidy(Path::new(r"D:\no such\Папка")),
            Path::new(r"D:\no such\Папка")
        );
    }

    #[test]
    fn sizes_read_naturally() {
        assert_eq!(format_size(0), "0 Б");
        assert_eq!(format_size(1023), "1023 Б");
        assert_eq!(format_size(1536), "1,5 КБ");
        assert_eq!(format_size(1024 * 1024 - 1), "1,0 МБ");
        assert_eq!(format_size(150 * 1024 * 1024), "150 МБ");
        assert_eq!(format_size(5 * 1024 * 1024 * 1024), "5,0 ГБ");
    }

    #[test]
    fn russian_plurals() {
        let forms = ["файл", "файла", "файлов"];
        for (n, text) in [
            (0, "0 файлов"),
            (1, "1 файл"),
            (3, "3 файла"),
            (11, "11 файлов"),
            (21, "21 файл"),
            (112, "112 файлов"),
        ] {
            assert_eq!(plural(n, forms), text);
        }
    }

    #[test]
    fn ambiguous_names_need_proof() {
        let names = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<HashSet<_>>();
        assert!(is_rebuildable("node_modules", &names(&[])));
        assert!(!is_rebuildable("target", &names(&["photos"])));
        assert!(is_rebuildable("target", &names(&["cargo.toml"])));
        assert!(!is_rebuildable("Library", &names(&["assets"])));
        assert!(is_rebuildable(
            "Library",
            &names(&["assets", "projectsettings"])
        ));
        assert!(is_rebuildable(
            "DerivedDataCache",
            &names(&["game.uproject"])
        ));
    }
}
