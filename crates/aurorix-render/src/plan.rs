use std::sync::OnceLock;
use std::time::Duration;

use aurorix_core::{soft_limit_for, HardwareProfile, CACHE_POOL_PERCENT, GIB_BYTES};

use crate::pool::RenderPoolConfig;
use crate::scheduler::SchedulerConfig;

pub const MAX_WORKERS: usize = 32;
pub const MIN_WORKERS: usize = 1;
pub const QUEUE_PER_WORKER: usize = 64;
pub const DEFAULT_TASK_TIMEOUT_SECS: u64 = 30;
pub const FALLBACK_MEMORY_BYTES: u64 = 2 * GIB_BYTES;

pub const IN_FLIGHT_PER_WORKER_BYTES: u64 = 48 << 20;
pub const SURFACE_SHARE: u64 = 25;
pub const TEXTURE_SHARE: u64 = 35;
pub const CARD_SHARE: u64 = 15;
pub const SCALED_SHARE: u64 = 15;
pub const SKIA_SHARE: u64 = 10;

pub const CACHE_SHARE_TOTAL: u64 =
    SURFACE_SHARE + TEXTURE_SHARE + CARD_SHARE + SCALED_SHARE + SKIA_SHARE;

pub const CACHE_POOL_LIMIT_PERCENT: u64 = CACHE_POOL_PERCENT;

pub fn cache_pool_bytes(mem_bytes: u64) -> u64 {
    soft_limit_for(mem_bytes) / 100 * CACHE_POOL_LIMIT_PERCENT
}

pub fn in_flight_bytes(mem_bytes: u64, workers: usize) -> u64 {
    let need = (workers.max(1) as u64).saturating_mul(IN_FLIGHT_PER_WORKER_BYTES);
    need.min(cache_pool_bytes(mem_bytes))
}

pub fn cache_remainder_bytes(mem_bytes: u64, workers: usize) -> u64 {
    cache_pool_bytes(mem_bytes).saturating_sub(in_flight_bytes(mem_bytes, workers))
}

pub fn share_of(rest_bytes: u64, share: u64) -> u64 {
    if CACHE_SHARE_TOTAL == 0 {
        return 0;
    }
    rest_bytes / CACHE_SHARE_TOTAL * share
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RendererPlan {
    pub pool: RenderPoolConfig,
    pub scheduler: SchedulerConfig,
    pub surface_cache_bytes: u64,
    pub card_bytes: u64,
    pub scaled_bytes: u64,
    pub skia_bytes: u64,
}

impl RendererPlan {
    pub fn threads(&self) -> usize {
        self.pool.threads
    }

    pub fn queue_capacity(&self) -> usize {
        self.pool.queue_capacity
    }

    pub fn memory_budget(&self) -> u64 {
        self.scheduler.max_in_flight_bytes
    }

    pub fn texture_bytes(&self) -> u64 {
        self.scheduler.texture_bytes
    }

    pub fn cache_bytes(&self) -> u64 {
        self.scheduler
            .max_in_flight_bytes
            .saturating_add(self.scheduler.texture_bytes)
            .saturating_add(self.surface_cache_bytes)
            .saturating_add(self.card_bytes)
            .saturating_add(self.scaled_bytes)
            .saturating_add(self.skia_bytes)
    }

    pub fn within_soft_limit(&self, mem_bytes: u64) -> bool {
        self.cache_bytes()
            <= soft_limit_for(mem_bytes) / 100 * CACHE_POOL_LIMIT_PERCENT
    }
}

pub fn reserved_cpus(cpus: usize) -> usize {
    cpus / 4
}

pub fn detect_workers(cpus: usize) -> usize {
    cpus.saturating_sub(reserved_cpus(cpus))
        .clamp(MIN_WORKERS, MAX_WORKERS)
}

pub fn detect_affordable_workers(mem_bytes: u64) -> usize {
    let affordable = usize::try_from(mem_bytes / GIB_BYTES).unwrap_or(usize::MAX);
    affordable.clamp(MIN_WORKERS, MAX_WORKERS)
}

pub fn detect_worker_count(cpus: usize, mem_bytes: u64) -> usize {
    detect_workers(cpus).min(detect_affordable_workers(mem_bytes))
}

pub fn detect_queue_capacity(workers: usize) -> usize {
    workers.max(1) * QUEUE_PER_WORKER
}

pub fn detect_pool_config(cpus: usize, mem_bytes: u64) -> RenderPoolConfig {
    let threads = detect_worker_count(cpus, mem_bytes);
    RenderPoolConfig {
        threads,
        queue_capacity: detect_queue_capacity(threads),
    }
}

pub fn detect_scheduler_config(cpus: usize, mem_bytes: u64) -> SchedulerConfig {
    detect_plan(cpus, mem_bytes).scheduler
}

pub fn detect_plan(cpus: usize, mem_bytes: u64) -> RendererPlan {
    let workers = detect_worker_count(cpus, mem_bytes);
    let rest = cache_remainder_bytes(mem_bytes, workers);
    RendererPlan {
        pool: detect_pool_config(cpus, mem_bytes),
        scheduler: SchedulerConfig {
            workers,
            queue_capacity: detect_queue_capacity(workers),
            max_in_flight_bytes: in_flight_bytes(mem_bytes, workers),
            texture_bytes: share_of(rest, TEXTURE_SHARE),
            task_timeout: Duration::from_secs(DEFAULT_TASK_TIMEOUT_SECS),
        },
        surface_cache_bytes: share_of(rest, SURFACE_SHARE),
        card_bytes: share_of(rest, CARD_SHARE),
        scaled_bytes: share_of(rest, SCALED_SHARE),
        skia_bytes: share_of(rest, SKIA_SHARE),
    }
}

pub fn probe_cpus() -> usize {
    std::thread::available_parallelism()
        .map(|value| value.get())
        .unwrap_or(1)
}

pub fn probe_memory_bytes() -> u64 {
    let Ok(meminfo) = std::fs::read_to_string("/proc/meminfo") else {
        return FALLBACK_MEMORY_BYTES;
    };
    parse_meminfo_total(&meminfo).unwrap_or(FALLBACK_MEMORY_BYTES)
}

pub fn parse_meminfo_total(meminfo: &str) -> Option<u64> {
    for line in meminfo.lines() {
        let Some(rest) = line.trim().strip_prefix("MemTotal:") else {
            continue;
        };
        let kilobytes = rest
            .split_whitespace()
            .next()
            .and_then(|token| token.parse::<u64>().ok())?;
        return Some(kilobytes.saturating_mul(1024));
    }
    None
}

pub fn current_plan() -> RendererPlan {
    static PLAN: OnceLock<RendererPlan> = OnceLock::new();
    *PLAN.get_or_init(|| {
        let profile = HardwareProfile::cached();
        fit_to_hardware(
            detect_plan(profile.effective_cores(), profile.memory_bytes()),
            *profile,
        )
    })
}

pub fn surface_cache_budget() -> u64 {
    live_scaled(current_plan().surface_cache_bytes)
}

pub fn card_budget() -> u64 {
    live_scaled(current_plan().card_bytes)
}

pub fn scaled_budget() -> u64 {
    live_scaled(current_plan().scaled_bytes)
}

pub fn skia_budget() -> u64 {
    current_plan().skia_bytes
}

pub fn in_flight_budget() -> u64 {
    current_plan().scheduler.max_in_flight_bytes
}

pub fn texture_budget() -> u64 {
    current_plan().scheduler.texture_bytes
}

pub fn concurrency_capacity() -> usize {
    current_plan().pool.queue_capacity
}

pub fn live_scaled(nominal: u64) -> u64 {
    HardwareProfile::cached().scaled_bytes(nominal)
}

pub fn budget_scale_permille() -> u64 {
    HardwareProfile::cached().budget_scale_permille()
}

fn fit_to_hardware(plan: RendererPlan, profile: HardwareProfile) -> RendererPlan {
    let threads = plan.pool.threads.min(profile.render_workers()).max(1);
    let mem_bytes = profile.memory_bytes();
    let rest = cache_remainder_bytes(mem_bytes, threads);
    RendererPlan {
        pool: RenderPoolConfig {
            threads,
            queue_capacity: detect_queue_capacity(threads),
        },
        scheduler: SchedulerConfig {
            workers: plan.scheduler.workers.min(threads).max(1),
            queue_capacity: detect_queue_capacity(threads),
            max_in_flight_bytes: in_flight_bytes(mem_bytes, threads),
            texture_bytes: share_of(rest, TEXTURE_SHARE),
            task_timeout: plan.scheduler.task_timeout,
        },
        surface_cache_bytes: share_of(rest, SURFACE_SHARE),
        card_bytes: share_of(rest, CARD_SHARE),
        scaled_bytes: share_of(rest, SCALED_SHARE),
        skia_bytes: share_of(rest, SKIA_SHARE),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPECS: [u64; 6] = [
        GIB_BYTES / 2,
        GIB_BYTES,
        2 * GIB_BYTES,
        8 * GIB_BYTES,
        32 * GIB_BYTES,
        128 * GIB_BYTES,
    ];

    #[test]
    fn shares_fill_the_cache_pool_exactly() {
        assert_eq!(CACHE_SHARE_TOTAL, 100, "份额必须正好铺满缓存池");
        assert_eq!(
            CACHE_POOL_LIMIT_PERCENT, 55,
            "缓存池要吃掉软水位的五成五"
        );
    }

    #[test]
    fn mid_range_machine_budgets_carry_two_huge_cards() {
        let memory = 7623 * 1024 * 1024;
        let soft = soft_limit_for(memory) >> 20;
        assert!(
            (960..=1150).contains(&soft),
            "7.6 GiB 机器的软水位应给到 960..1150 MiB, 实际 {soft} MiB"
        );
        let pool = cache_pool_bytes(memory) >> 20;
        assert!(
            (450..=600).contains(&pool),
            "7.6 GiB 机器的预算池应给到 450..600 MiB, 实际 {pool} MiB"
        );
        let plan = detect_plan(2, memory);
        let in_flight = plan.memory_budget();
        assert!(
            in_flight >= plan.threads() as u64 * IN_FLIGHT_PER_WORKER_BYTES,
            "在飞预算必须让每个线程都能独吞一张超清大卡"
        );
        let two_cards = 2 * 32 * 1024 * 1024;
        assert!(
            in_flight >= two_cards,
            "在飞预算必须容得下两张 B50 画布同时渲染, 实际 {in_flight}"
        );
        let texture = plan.texture_bytes() >> 20;
        let scaled = plan.scaled_bytes >> 20;
        assert!(
            texture + scaled >= 200,
            "曲绘与缩放缓存合计应达到 200 MiB 以上, 实际 {} MiB",
            texture + scaled
        );
        let surface = plan.surface_cache_bytes >> 20;
        assert!(
            (96..=128).contains(&surface),
            "表面复用池应给到 96..128 MiB, 实际 {surface} MiB"
        );
        assert!(
            plan.card_bytes >> 20 >= 60,
            "卡片成品缓存太小: {} MiB",
            plan.card_bytes >> 20
        );
        assert!(
            plan.cache_bytes() <= cache_pool_bytes(memory),
            "各项预算之和不能超过预算池"
        );
    }

    #[test]
    fn every_hardware_spec_keeps_the_budget_invariant() {
        for memory in SPECS {
            for cpus in [1usize, 2, 8, 32, 128] {
                let plan = detect_plan(cpus, memory);
                let soft = soft_limit_for(memory);
                let pool = cache_pool_bytes(memory);
                assert!(
                    pool <= soft / 100 * CACHE_POOL_LIMIT_PERCENT,
                    "{memory} 字节硬件下缓存池超出了软水位份额"
                );
                assert!(
                    plan.cache_bytes() <= pool,
                    "{memory} 字节硬件下各项预算之和 {} 超过缓存池 {pool}",
                    plan.cache_bytes()
                );
                assert!(
                    plan.threads() >= MIN_WORKERS && plan.threads() <= MAX_WORKERS,
                    "线程数必须落在合法区间"
                );
                assert!(
                    plan.queue_capacity() == plan.threads() * QUEUE_PER_WORKER,
                    "队列深度必须随线程数线性缩放"
                );
                assert!(plan.memory_budget() > 0, "在飞预算必须为正");
                let need = plan.threads() as u64 * IN_FLIGHT_PER_WORKER_BYTES;
                assert_eq!(
                    plan.memory_budget(),
                    need.min(cache_pool_bytes(memory)),
                    "在飞预算必须等于线程数需要与预算池的较小值"
                );
            }
        }
    }

    #[test]
    fn tiny_machine_shrinks_to_single_worker() {
        let plan = detect_plan(32, GIB_BYTES / 2);
        assert_eq!(plan.threads(), 1, "半 G 内存只允许一条渲染线程");
        let bigger = detect_plan(32, 2 * GIB_BYTES);
        assert_eq!(bigger.threads(), 2, "两 G 内存给出两条渲染线程");
    }

    #[test]
    fn many_cores_scale_up_until_the_memory_ceiling() {
        let plan = detect_plan(32, 64 * GIB_BYTES);
        assert_eq!(plan.threads(), 24, "32 核应当用满到预留后的核数");
        let capped = detect_plan(128, 128 * GIB_BYTES);
        assert_eq!(capped.threads(), MAX_WORKERS, "超高核数应收敛到上限");
        let starved = detect_plan(32, 4 * GIB_BYTES);
        assert_eq!(starved.threads(), 4, "内存不足时按内存收缩线程");
    }

    #[test]
    fn budgets_grow_sublinearly_with_memory() {
        let small = detect_plan(4, 2 * GIB_BYTES);
        let large = detect_plan(4, 64 * GIB_BYTES);
        assert!(
            large.cache_bytes() > small.cache_bytes(),
            "更大内存必须换来更大的缓存预算"
        );
        assert!(
            large.cache_bytes() < small.cache_bytes() * 32,
            "缓存预算的增长必须慢于内存增长"
        );
    }

    #[test]
    fn queue_and_timeout_follow_the_workers() {
        let config = detect_scheduler_config(8, 8 * GIB_BYTES);
        assert_eq!(config.queue_capacity, config.workers * QUEUE_PER_WORKER);
        assert_eq!(config.task_timeout, Duration::from_secs(DEFAULT_TASK_TIMEOUT_SECS));
        assert_eq!(config.texture_capacity(), config.texture_bytes);
    }

    #[test]
    fn meminfo_total_is_parsed_with_fallback() {
        assert_eq!(
            parse_meminfo_total("MemTotal:       16384000 kB\nMemFree: 1 kB\n"),
            Some(16384000 * 1024)
        );
        assert_eq!(parse_meminfo_total("MemTotal: abc kB\n"), None);
        assert_eq!(parse_meminfo_total(""), None);
    }

    #[test]
    fn reserved_cores_keep_headroom_on_every_shape() {
        assert_eq!(reserved_cpus(1), 0, "单核不能再预留");
        assert_eq!(reserved_cpus(2), 0, "双核必须两条线程都上");
        assert_eq!(reserved_cpus(8), 2);
        assert_eq!(reserved_cpus(32), 8);
        assert_eq!(reserved_cpus(64), 16, "高核数按四分之一预留");
    }
}
