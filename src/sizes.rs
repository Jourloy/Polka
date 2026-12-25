//! Folder sizes. All folders of a listing are walked at once on a thread pool; the totals grow
//! while the walk runs, so the list shows live numbers instead of an hourglass.

use rayon::prelude::*;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

/// A finished total is reused for this long; F5 drops it sooner.
const FRESH: Duration = Duration::from_secs(60);
/// Levels below the scanned folder whose totals are remembered.
const REMEMBER_DEPTH: usize = 2;

static CACHE: LazyLock<Mutex<HashMap<PathBuf, (u64, Instant)>>> = LazyLock::new(Default::default);

static POOL: LazyLock<rayon::ThreadPool> = LazyLock::new(|| {
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
    rayon::ThreadPoolBuilder::new()
        // Leaves cores for the interface and for other programs.
        .num_threads(cores.clamp(2, 12) - 1)
        // Work stealing nests walks of deep trees on one stack.
        .stack_size(16 * 1024 * 1024)
        .thread_name(|i| format!("sizes-{i}"))
        .build()
        .expect("size pool")
});

#[derive(Default)]
pub struct Total {
    bytes: AtomicU64,
    done: AtomicBool,
    /// Something inside could not be read, so the total is a lower bound.
    partial: AtomicBool,
}

impl Total {
    pub fn bytes(&self) -> u64 {
        self.bytes.load(Relaxed)
    }
    pub fn done(&self) -> bool {
        self.done.load(Relaxed)
    }
    pub fn partial(&self) -> bool {
        self.partial.load(Relaxed)
    }
}

/// The totals of the folders in one listing.
#[derive(Default)]
pub struct Sizes {
    items: HashMap<PathBuf, Arc<Total>>,
    cancel: Arc<AtomicBool>,
}

impl Sizes {
    pub fn get(&self, path: &Path) -> Option<&Total> {
        self.items.get(path).map(|t| &**t)
    }

    pub fn running(&self) -> bool {
        self.items.values().any(|t| !t.done())
    }

    pub fn forget(&mut self, path: &Path) {
        self.items.remove(path);
    }

    /// Starts walking the folders that are not known yet.
    pub fn add(&mut self, folders: impl IntoIterator<Item = PathBuf>) {
        let mut work = Vec::new();
        for path in folders {
            if self.items.contains_key(&path) {
                continue;
            }
            let total = Arc::new(Total::default());
            if let Some(bytes) = cached(&path) {
                total.bytes.store(bytes, Relaxed);
                total.done.store(true, Relaxed);
            } else {
                work.push((path.clone(), total.clone()));
            }
            self.items.insert(path, total);
        }
        if work.is_empty() {
            return;
        }
        let cancel = self.cancel.clone();
        POOL.spawn(move || {
            work.par_iter().for_each(|(path, total)| {
                walk(path, 0, total, &cancel);
                total.done.store(true, Relaxed);
            });
        });
    }
}

impl Drop for Sizes {
    fn drop(&mut self) {
        self.cancel.store(true, Relaxed);
    }
}

pub fn cached(path: &Path) -> Option<u64> {
    let cache = CACHE.lock().unwrap();
    cache
        .get(path)
        .filter(|(_, at)| at.elapsed() < FRESH)
        .map(|(bytes, _)| *bytes)
}

/// Forgets every total that `path` takes part in: the folders above it and below it.
pub fn invalidate(path: &Path) {
    CACHE
        .lock()
        .unwrap()
        .retain(|known, _| !known.starts_with(path) && !path.starts_with(known));
}

fn walk(dir: &Path, depth: usize, total: &Total, cancel: &AtomicBool) -> u64 {
    if cancel.load(Relaxed) {
        return 0;
    }
    let Ok(items) = std::fs::read_dir(dir) else {
        total.partial.store(true, Relaxed);
        return 0;
    };
    let mut own = 0;
    let mut folders = Vec::new();
    for item in items.flatten() {
        // Links are skipped: what they point to is counted where it really lies.
        match item.file_type() {
            Ok(kind) if kind.is_dir() => folders.push(item.path()),
            Ok(kind) if kind.is_file() => own += item.metadata().map_or(0, |m| m.len()),
            _ => {}
        }
    }
    total.bytes.fetch_add(own, Relaxed);
    let below: u64 = folders
        .par_iter()
        .map(|path| walk(path, depth + 1, total, cancel))
        .sum();
    let sum = own + below;
    if depth <= REMEMBER_DEPTH && !cancel.load(Relaxed) {
        CACHE
            .lock()
            .unwrap()
            .insert(dir.to_path_buf(), (sum, Instant::now()));
    }
    sum
}

/// Rectangles `[x, y, width, height]` with areas proportional to `values` (sorted, largest first),
/// kept close to squares: Bruls, Huizing, van Wijk, "Squarified Treemaps".
pub fn treemap(values: &[f64], width: f64, height: f64) -> Vec<[f64; 4]> {
    let sum: f64 = values.iter().sum();
    if sum <= 0. || width <= 0. || height <= 0. {
        return vec![[0.; 4]; values.len()];
    }
    let scale = width * height / sum;
    let worst = |row: &[f64], area: f64, side: f64| {
        let (max, min) = (row[0] * scale, row[row.len() - 1] * scale);
        (side * side * max / (area * area)).max(area * area / (side * side * min.max(1e-9)))
    };
    let mut out = Vec::with_capacity(values.len());
    let (mut x, mut y, mut w, mut h) = (0., 0., width, height);
    let mut start = 0;
    while start < values.len() {
        let side = w.min(h).max(1e-9);
        let mut end = start + 1;
        let mut area = values[start] * scale;
        while end < values.len() {
            let next = area + values[end] * scale;
            if worst(&values[start..=end], next, side) > worst(&values[start..end], area, side) {
                break;
            }
            area = next;
            end += 1;
        }
        let thickness = area / side;
        let mut offset = 0.;
        for value in &values[start..end] {
            let length = if thickness > 0. {
                value * scale / thickness
            } else {
                0.
            };
            out.push(if w >= h {
                [x, y + offset, thickness, length]
            } else {
                [x + offset, y, length, thickness]
            });
            offset += length;
        }
        if w >= h {
            x += thickness;
            w = (w - thickness).max(0.);
        } else {
            y += thickness;
            h = (h - thickness).max(0.);
        }
        start = end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_nested_files_and_remembers_levels() {
        let root = std::env::temp_dir().join(format!("polka-sizes-{}", std::process::id()));
        std::fs::create_dir_all(root.join("a/b/c")).unwrap();
        std::fs::write(root.join("a/one"), [0; 100]).unwrap();
        std::fs::write(root.join("a/b/two"), [0; 20]).unwrap();
        std::fs::write(root.join("a/b/c/three"), [0; 3]).unwrap();

        let mut sizes = Sizes::default();
        sizes.add([root.join("a")]);
        while sizes.running() {
            std::thread::yield_now();
        }
        let total = sizes.get(&root.join("a")).unwrap();
        assert_eq!((total.bytes(), total.partial()), (123, false));
        assert_eq!(cached(&root.join("a/b")), Some(23));

        invalidate(&root.join("a/b/two"));
        assert_eq!(cached(&root.join("a")), None);
        assert_eq!(cached(&root.join("a/b/c")), Some(3));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn treemap_fills_the_area_in_proportion() {
        let values = [50., 25., 15., 7., 3.];
        let rects = treemap(&values, 200., 100.);
        for (value, [x, y, w, h]) in values.iter().zip(&rects) {
            assert!((w * h - value * 200.).abs() < 1e-6);
            assert!(*x >= 0. && *y >= 0. && x + w <= 200.001 && y + h <= 100.001);
        }
        assert_eq!(treemap(&[0., 0.], 10., 10.).len(), 2);
    }
}
