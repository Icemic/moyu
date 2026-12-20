//! Rotating file output for the standalone desktop logger.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

const FILE_LIMIT: usize = 1024 * 1024;
const BACKUPS: usize = 4;
const EMERGENCY_LIMIT: usize = 8 * 1024;
static LOG: OnceLock<FileLog> = OnceLock::new();

struct FileLog {
    path: PathBuf,
    // The initial handle stays open and locked even after rotation. Panic output
    // uses it directly so it never waits for the normal writer's mutex.
    emergency: File,
    emergency_written: AtomicBool,
    writer: Mutex<Writer>,
    failed: AtomicBool,
}

struct Writer {
    file: File,
    bytes: usize,
    segment: usize,
}

pub(crate) fn path() -> Option<&'static Path> {
    LOG.get().map(|log| log.path.as_path())
}

/// Fatal reports bypass normal logger locks and filters, including during a panic.
pub(crate) fn write_fatal(message: &str) {
    if let Some(log) = LOG.get() {
        if !log.emergency_written.swap(true, Ordering::Relaxed) {
            let mut line = format!("[{}] ERROR {message}\n", timestamp());
            truncate_line(&mut line, EMERGENCY_LIMIT);
            let mut file = &log.emergency;
            if let Err(error) = file.write_all(line.as_bytes()) {
                eprintln!(
                    "Failed to write emergency log {}: {error}",
                    log.path.display()
                );
            }
        }
    }
}

/// Open before configuration loading; failure leaves the existing logger available.
pub(crate) fn initialize() -> std::io::Result<()> {
    #[cfg(windows)]
    let root = dirs::data_local_dir().map(|root| root.join("moyu").join("logs"));
    #[cfg(macos)]
    let root = dirs::home_dir().map(|home| home.join("Library/Logs/moyu"));
    #[cfg(linux)]
    let root = dirs::state_dir().map(|root| root.join("moyu").join("logs"));
    let root = root.ok_or_else(|| std::io::Error::other("user log directory unavailable"))?;

    let executable = std::env::current_exe()?;
    let stem: String = executable
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("game")
        .to_lowercase()
        .chars()
        .take(48)
        .collect();
    // A stable non-cryptographic hash distinguishes installations with the same name.
    let hash = executable
        .as_os_str()
        .as_encoded_bytes()
        .iter()
        .fold(0xcbf29ce484222325_u64, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
        });
    let directory = root.join(format!("{stem}-{hash:016x}"));
    fs::create_dir_all(&directory)?;
    let path = directory.join(format!("moyu-{}-{}.log", timestamp(), std::process::id()));
    let file = OpenOptions::new()
        .read(true)
        .append(true)
        .create_new(true)
        .open(&path)?;
    // Cleanup skips sessions locked by another running game instance.
    file.try_lock().map_err(std::io::Error::other)?;
    let emergency = file.try_clone()?;
    let header = format!(
        "Moyu {} / {}-{}\nExecutable: {}\nWorking directory: {}\n",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        executable.display(),
        std::env::current_dir().map_or_else(
            |error| format!("<unavailable: {error}>"),
            |path| path.display().to_string()
        ),
    );
    let mut output = &file;
    output.write_all(header.as_bytes())?;
    LOG.set(FileLog {
        path: path.clone(),
        emergency,
        emergency_written: AtomicBool::new(false),
        writer: Mutex::new(Writer {
            file,
            bytes: header.len(),
            segment: 0,
        }),
        failed: AtomicBool::new(false),
    })
    .map_err(|_| std::io::Error::other("file log already initialized"))?;
    prune_old_logs(&directory, &path);
    Ok(())
}

/// Group rotated files by run and retain ten runs, including the current one.
fn prune_old_logs(directory: &Path, current: &Path) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    let mut runs = BTreeMap::<_, Vec<PathBuf>>::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(stem) = name.strip_suffix(".log") else {
            continue;
        };
        let Some(numbers) = stem.strip_prefix("moyu-") else {
            continue;
        };
        let mut parts = numbers.split('-');
        let Some(time) = parts
            .next()
            .filter(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
            .and_then(|part| part.parse::<u128>().ok())
        else {
            continue;
        };
        let Some(pid) = parts
            .next()
            .filter(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
            .and_then(|part| part.parse::<u32>().ok())
        else {
            continue;
        };
        if let Some(part) = parts.next() {
            if !matches!(part, "1" | "2" | "3" | "4") || parts.next().is_some() {
                continue;
            }
        }
        if entry.file_type().is_ok_and(|kind| kind.is_file()) {
            runs.entry((time, pid)).or_default().push(entry.path());
        }
    }
    let mut retained = 0;
    for (_, files) in runs.into_iter().rev() {
        if files.iter().any(|path| path == current) {
            continue;
        }
        if retained < 9 {
            retained += 1;
            continue;
        }
        let Some(base) = files.iter().find(|path| {
            path.file_stem()
                .is_some_and(|stem| stem.to_string_lossy().split('-').count() == 3)
        }) else {
            continue;
        };
        if let Ok(file) = OpenOptions::new().read(true).append(true).open(base) {
            if file.try_lock().is_ok() {
                for path in files.iter().filter(|path| *path != base) {
                    let _ = fs::remove_file(path);
                }
                let _ = fs::remove_file(base);
            }
        }
    }
}

impl FileLog {
    /// Serialize ordinary records and rotate bounded files for the current run.
    fn append(&self, record: &log::Record) {
        if self.failed.load(Ordering::Relaxed) {
            return;
        }
        // Format outside the mutex so a Display implementation cannot panic under it.
        let mut line = format!(
            "[{}] {} {} {}\n",
            timestamp(),
            record.level(),
            record.target(),
            record.args()
        );
        truncate_line(&mut line, FILE_LIMIT);
        let mut writer = self
            .writer
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let result = (|| -> std::io::Result<()> {
            if writer.bytes + line.len() > FILE_LIMIT {
                // Preserve the first file for startup and emergency diagnostics.
                // Reuse four numbered files for the most recent runtime records.
                let segment = writer.segment % BACKUPS + 1;
                let path = self.path.with_file_name(format!(
                    "{}-{segment}.log",
                    self.path.file_stem().unwrap().to_string_lossy()
                ));
                writer.file = OpenOptions::new()
                    .write(true)
                    .truncate(true)
                    .create(true)
                    .open(path)?;
                writer.segment = segment;
                writer.bytes = 0;
            }
            writer.file.write_all(line.as_bytes())?;
            writer.bytes += line.len();
            Ok(())
        })();
        if let Err(error) = result {
            self.failed.store(true, Ordering::Relaxed);
            eprintln!("Failed to write log {}: {error}", self.path.display());
        }
    }
}

fn timestamp() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

fn truncate_line(line: &mut String, limit: usize) {
    if line.len() > limit {
        let mut end = limit.saturating_sub(1);
        while !line.is_char_boundary(end) {
            end -= 1;
        }
        line.truncate(end);
        line.push('\n');
    }
}

pub(crate) struct FileLogger {
    pub(crate) backend: env_logger::Logger,
}

impl log::Log for FileLogger {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        self.backend.enabled(metadata)
    }

    fn log(&self, record: &log::Record) {
        // matches() includes RUST_LOG's message regex, which enabled() cannot check.
        if self.backend.matches(record) {
            if let Some(log) = LOG.get() {
                log.append(record);
            }
            self.backend.log(record);
        }
    }

    fn flush(&self) {
        if let Some(log) = LOG.get() {
            let mut writer = log.writer.lock().unwrap_or_else(|error| error.into_inner());
            let _ = writer.file.flush();
        }
        self.backend.flush();
    }
}
