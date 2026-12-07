//! Фоновый event-driven сервис DDC/CI на `Condvar` (0% CPU в простое, коалесцирование команд ползунка).

use crate::ddc::{enumerate_monitors, set_brightness_for_key};
use crate::logging::log_line;
use display_core::MonitorSnapshot;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const MIN_WRITE_INTERVAL: Duration = Duration::from_millis(35);

struct QueueState {
    shutdown: bool,
    refresh_pending: bool,
    pending_writes: HashMap<String, u8>,
    write_order: VecDeque<String>,
}

/// Управляет фоновым потоком опроса и применения яркости DDC/CI.
pub struct DisplayService {
    shared: Arc<(Mutex<QueueState>, Condvar)>,
    worker: Option<JoinHandle<()>>,
}

impl DisplayService {
    /// Запускает фоновый поток и сразу выполняет первичный опрос мониторов.
    pub fn start(on_update: Arc<dyn Fn(Vec<MonitorSnapshot>) + Send + Sync>) -> Self {
        let shared = Arc::new((
            Mutex::new(QueueState {
                shutdown: false,
                refresh_pending: true,
                pending_writes: HashMap::new(),
                write_order: VecDeque::new(),
            }),
            Condvar::new(),
        ));
        let worker_shared = Arc::clone(&shared);

        let worker = thread::spawn(move || {
            let mut last_write_at: HashMap<String, Instant> = HashMap::new();
            loop {
                enum Task {
                    Refresh,
                    Write(String, u8),
                    Exit,
                }

                let task = {
                    let (lock, cv) = &*worker_shared;
                    let mut st = match lock.lock() {
                        Ok(g) => g,
                        Err(_) => return,
                    };
                    loop {
                        if st.shutdown {
                            break Task::Exit;
                        }
                        if let Some(key) = st.write_order.pop_front() {
                            if let Some(pct) = st.pending_writes.remove(&key) {
                                break Task::Write(key, pct);
                            }
                            continue;
                        }
                        if st.refresh_pending {
                            st.refresh_pending = false;
                            break Task::Refresh;
                        }
                        st = match cv.wait(st) {
                            Ok(g) => g,
                            Err(_) => return,
                        };
                    }
                };

                match task {
                    Task::Exit => break,
                    Task::Refresh => {
                        let list = enumerate_monitors();
                        on_update(list);
                    }
                    Task::Write(key, pct) => {
                        if let Some(prev) = last_write_at.get(&key) {
                            let elapsed = prev.elapsed();
                            if elapsed < MIN_WRITE_INTERVAL {
                                thread::sleep(MIN_WRITE_INTERVAL - elapsed);
                            }
                        }
                        let latest_pct = {
                            let (lock, _) = &*worker_shared;
                            lock.lock()
                                .ok()
                                .and_then(|mut st| st.pending_writes.remove(&key))
                                .unwrap_or(pct)
                        };
                        if let Err(err) = set_brightness_for_key(&key, latest_pct) {
                            log_line(&format!("Ошибка записи яркости {key}={latest_pct}%: {err}"));
                        }
                        last_write_at.insert(key, Instant::now());
                    }
                }
            }
        });

        Self {
            shared,
            worker: Some(worker),
        }
    }

    /// Ставит в очередь повторный опрос мониторов.
    pub fn request_refresh(&self) {
        let (lock, cv) = &*self.shared;
        if let Ok(mut st) = lock.lock() {
            st.refresh_pending = true;
            cv.notify_one();
        }
    }

    /// Ставит в очередь изменение яркости; повторные значения по одному ключу объединяются.
    pub fn set_brightness(&self, key: String, percent: u8) {
        let (lock, cv) = &*self.shared;
        if let Ok(mut st) = lock.lock() {
            let clamped = percent.min(100);
            if !st.pending_writes.contains_key(&key) {
                st.write_order.push_back(key.clone());
            }
            st.pending_writes.insert(key, clamped);
            cv.notify_one();
        }
    }
}

impl Drop for DisplayService {
    fn drop(&mut self) {
        let (lock, cv) = &*self.shared;
        if let Ok(mut st) = lock.lock() {
            st.shutdown = true;
            cv.notify_all();
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}
