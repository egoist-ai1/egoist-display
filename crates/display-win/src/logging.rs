//! Кольцевой лог в `%LOCALAPPDATA%\EgoistDisplay\app.log` и пути конфигурации.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_LOG_BYTES: u64 = 256 * 1024;

static LOG_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

/// Возвращает каталог данных приложения `%LOCALAPPDATA%\EgoistDisplay`.
pub fn app_data_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("EgoistDisplay")
}

/// Возвращает путь к файлу конфигурации.
pub fn config_path() -> PathBuf {
    app_data_dir().join("config.json")
}

/// Возвращает путь к файлу лога.
pub fn log_path() -> PathBuf {
    app_data_dir().join("app.log")
}

/// Возвращает путь к резервной копии исходных гамма-кривых мониторов.
pub fn gamma_backup_path() -> PathBuf {
    app_data_dir().join("gamma-backup.json")
}

/// Пишет строку с отметкой времени в `%LOCALAPPDATA%\EgoistDisplay\app.log`.
pub fn log_line(msg: &str) {
    let lock = LOG_LOCK.get_or_init(|| Mutex::new(()));
    let Ok(_guard) = lock.lock() else {
        return;
    };

    let path = log_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }

    if let Ok(meta) = fs::metadata(&path) {
        if meta.len() > MAX_LOG_BYTES {
            let backup = path.with_extension("log.old");
            let _ = fs::remove_file(&backup);
            let _ = fs::rename(&path, &backup);
        }
    }

    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "[{secs}] {msg}");
    }
}
