//! 纯 Rust 后台异步资产预取线程（1~2 线程）。
//!
//! 严格工程红线：
//! 1. 后台线程仅持有 `Arc<Cs2Vfs>` 与 `GameProfile`，**绝对禁止触碰任何 `godot::*` 对象**；
//! 2. 内部所有互斥锁统一实现 Poison 自愈恢复（`unwrap_or_else(|p| p.into_inner())`）；
//! 3. 预取结果池设置严格 CPU 内存上限（默认 32 MB / 最多 8 条），超限自动淘汰最旧未消费项；
//! 4. 结构体 `Drop` 时发送退出信号并优雅 `join` 全部线程，杜绝线程残留。

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

use cs2_core::profile::GameProfile;
use cs2_core::stage::{compose_sprite_from_vfs, ComposedSprite};
use cs2_core::vfs::Cs2Vfs;

/// 预取结果池默认 CPU 字节上限（32 MB，确保移动端 RSS 严守安全水位）。
pub const PREFETCH_CPU_BUDGET_BYTES: usize = 32 * 1024 * 1024;
/// 预取结果池最大条目数。
pub const PREFETCH_MAX_ENTRIES: usize = 8;

struct QueueState {
    pending: VecDeque<String>,
    in_flight: HashSet<String>,
    shutdown: bool,
}

struct ReadyPool {
    map: HashMap<String, ComposedSprite>,
    order: VecDeque<String>,
    total_bytes: usize,
}

impl ReadyPool {
    fn new() -> Self {
        Self {
            map: HashMap::new(),
            order: VecDeque::new(),
            total_bytes: 0,
        }
    }

    fn insert(&mut self, key: String, sprite: ComposedSprite) {
        let bytes = sprite.rgba.len();
        if let Some(old) = self.map.remove(&key) {
            self.total_bytes = self.total_bytes.saturating_sub(old.rgba.len());
            self.order.retain(|k| k != &key);
        }
        // 单张图本身若超出预算则不长期滞留预取池（超大 CG 直接跳过常驻预取）
        if bytes > PREFETCH_CPU_BUDGET_BYTES || sprite.non_lru {
            return;
        }
        while self.total_bytes + bytes > PREFETCH_CPU_BUDGET_BYTES
            || self.map.len() >= PREFETCH_MAX_ENTRIES
        {
            if let Some(evict_k) = self.order.pop_front() {
                if let Some(evicted) = self.map.remove(&evict_k) {
                    self.total_bytes = self.total_bytes.saturating_sub(evicted.rgba.len());
                }
            } else {
                break;
            }
        }
        self.total_bytes += bytes;
        self.order.push_back(key.clone());
        self.map.insert(key, sprite);
    }

    fn take(&mut self, key: &str) -> Option<ComposedSprite> {
        let sprite = self.map.remove(key)?;
        self.total_bytes = self.total_bytes.saturating_sub(sprite.rgba.len());
        self.order.retain(|k| k != key);
        Some(sprite)
    }

    fn clear(&mut self) {
        self.map.clear();
        self.order.clear();
        self.total_bytes = 0;
    }
}

/// 纯 Rust 双工人后台预取器。
pub struct PrefetchWorker {
    queue: Arc<(Mutex<QueueState>, Condvar)>,
    ready: Arc<Mutex<ReadyPool>>,
    handles: Vec<JoinHandle<()>>,
}

impl PrefetchWorker {
    /// 启动 `worker_count` 条纯 Rust 预取线程（自动钳制在 `1..=2` 之间）。
    pub fn spawn(vfs: Arc<Cs2Vfs>, profile: GameProfile, worker_count: usize) -> Self {
        let n = worker_count.clamp(1, 2);
        let queue = Arc::new((
            Mutex::new(QueueState {
                pending: VecDeque::new(),
                in_flight: HashSet::new(),
                shutdown: false,
            }),
            Condvar::new(),
        ));
        let ready = Arc::new(Mutex::new(ReadyPool::new()));
        let mut handles = Vec::with_capacity(n);

        for idx in 0..n {
            let q = Arc::clone(&queue);
            let r = Arc::clone(&ready);
            let v = Arc::clone(&vfs);
            let handle = thread::Builder::new()
                .name(format!("cs2-prefetch-{idx}"))
                .spawn(move || worker_loop(q, r, v, profile))
                .expect("spawn cs2-prefetch thread");
            handles.push(handle);
        }

        Self {
            queue,
            ready,
            handles,
        }
    }

    /// 投递一批前瞻资产规格（自动去重，忽略已在池或队列中的项）。
    pub fn enqueue_assets(&self, assets: &[String]) {
        if assets.is_empty() {
            return;
        }
        let ready_guard = self.ready.lock().unwrap_or_else(|p| p.into_inner());
        let (lock, cvar) = &*self.queue;
        let mut q = lock.lock().unwrap_or_else(|p| p.into_inner());
        if q.shutdown {
            return;
        }
        let mut added = false;
        for spec in assets {
            let key = spec.trim().to_ascii_lowercase();
            if key.is_empty()
                || ready_guard.map.contains_key(&key)
                || q.in_flight.contains(&key)
                || q.pending.iter().any(|p| p.eq_ignore_ascii_case(&key))
            {
                continue;
            }
            if q.pending.len() >= 12 {
                break;
            }
            q.pending.push_back(spec.clone());
            added = true;
        }
        drop(ready_guard);
        if added {
            cvar.notify_all();
        }
    }

    /// 尝试直接取走后台已解码完成的 `ComposedSprite`（零等待；取走后所有权移交主线程，上传完即 `drop`）。
    pub fn take_ready(&self, asset_spec: &str) -> Option<ComposedSprite> {
        let key = asset_spec.trim().to_ascii_lowercase();
        let mut pool = self.ready.lock().unwrap_or_else(|p| p.into_inner());
        pool.take(&key)
    }

    /// 清空全部未消费 CPU 预取缓冲（响应内存警告或切换场景）。
    pub fn clear_ready(&self) {
        let mut pool = self.ready.lock().unwrap_or_else(|p| p.into_inner());
        pool.clear();
    }
}

impl Drop for PrefetchWorker {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.queue;
        {
            let mut q = lock.lock().unwrap_or_else(|p| p.into_inner());
            q.shutdown = true;
            q.pending.clear();
            cvar.notify_all();
        }
        for h in self.handles.drain(..) {
            let _ = h.join();
        }
        self.clear_ready();
    }
}

fn worker_loop(
    queue: Arc<(Mutex<QueueState>, Condvar)>,
    ready: Arc<Mutex<ReadyPool>>,
    vfs: Arc<Cs2Vfs>,
    profile: GameProfile,
) {
    let (lock, cvar) = &*queue;
    loop {
        let spec = {
            let mut q = lock.lock().unwrap_or_else(|p| p.into_inner());
            while !q.shutdown && q.pending.is_empty() {
                q = cvar.wait(q).unwrap_or_else(|p| p.into_inner());
            }
            if q.shutdown {
                break;
            }
            let Some(next) = q.pending.pop_front() else {
                continue;
            };
            let key = next.trim().to_ascii_lowercase();
            q.in_flight.insert(key);
            next
        };

        let key = spec.trim().to_ascii_lowercase();
        // 严格仅做纯 Rust CPU 解码与立绘差分合成，绝不触碰任何 godot::* API
        if let Ok(sprite) = compose_sprite_from_vfs(&vfs, &spec, None, &profile) {
            let mut pool = ready.lock().unwrap_or_else(|p| p.into_inner());
            pool.insert(key.clone(), sprite);
        }

        let mut q = lock.lock().unwrap_or_else(|p| p.into_inner());
        q.in_flight.remove(&key);
    }
}
