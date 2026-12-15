use std::time::Duration;

use aurorix_core::{soft_limit_for, GIB_BYTES};
use aurorix_render::plan::{
    cache_pool_bytes, cache_remainder_bytes, detect_affordable_workers, detect_plan,
    detect_pool_config, detect_queue_capacity, detect_scheduler_config, detect_worker_count,
    detect_workers, in_flight_bytes, parse_meminfo_total, reserved_cpus, share_of,
    CACHE_POOL_LIMIT_PERCENT, CACHE_SHARE_TOTAL, IN_FLIGHT_PER_WORKER_BYTES, MAX_WORKERS,
    MIN_WORKERS, QUEUE_PER_WORKER,
};

const SPECS: [u64; 5] = [
    GIB_BYTES / 2,
    2 * GIB_BYTES,
    8 * GIB_BYTES,
    32 * GIB_BYTES,
    128 * GIB_BYTES,
];

#[test]
fn cpu_headroom_is_ratio_based() {
    assert_eq!(reserved_cpus(1), 0, "单核不能再预留");
    assert_eq!(reserved_cpus(2), 0);
    assert_eq!(reserved_cpus(8), 2);
    assert_eq!(reserved_cpus(32), 8);
    assert_eq!(reserved_cpus(64), 16);
    assert_eq!(detect_workers(1), MIN_WORKERS, "单核也要给出可用线程");
    assert_eq!(detect_workers(2), 2, "双核必须两条线程一起上");
    assert_eq!(detect_workers(8), 6);
    assert_eq!(detect_workers(128), MAX_WORKERS, "超高核数收敛到上限");
}

#[test]
fn affordable_workers_track_the_memory_ratio() {
    assert_eq!(detect_affordable_workers(GIB_BYTES / 2), 1);
    assert_eq!(detect_affordable_workers(2 * GIB_BYTES), 2);
    assert_eq!(detect_affordable_workers(8 * GIB_BYTES), 8);
    assert_eq!(detect_affordable_workers(512 * GIB_BYTES), MAX_WORKERS);
    assert_eq!(
        detect_worker_count(32, GIB_BYTES / 2),
        1,
        "内存不足时按内存收缩线程"
    );
    assert_eq!(detect_worker_count(1, 64 * GIB_BYTES), MIN_WORKERS);
}

#[test]
fn budget_invariant_holds_on_every_spec() {
    assert_eq!(CACHE_SHARE_TOTAL, 100, "份额必须铺满缓存池");
    for memory in SPECS {
        for cpus in [1usize, 2, 8, 32, 128] {
            let plan = detect_plan(cpus, memory);
            let soft = soft_limit_for(memory);
            assert!(
                cache_pool_bytes(memory) <= soft / 100 * CACHE_POOL_LIMIT_PERCENT,
                "{memory} 字节硬件下缓存池超出软水位份额"
            );
            assert!(
                plan.cache_bytes() <= cache_pool_bytes(memory),
                "{memory} 字节硬件下预算之和 {} 超过缓存池",
                plan.cache_bytes()
            );
            assert!(
                plan.within_soft_limit(memory),
                "{memory} 字节硬件下预算违反软水位不变量"
            );
            assert!(plan.memory_budget() > 0, "在飞预算必须为正");
            assert!(plan.texture_bytes() > 0, "纹理预算必须为正");
            assert_eq!(
                plan.memory_budget(),
                (plan.threads() as u64 * IN_FLIGHT_PER_WORKER_BYTES).min(cache_pool_bytes(memory)),
                "在飞预算必须覆盖全部渲染线程的超清大卡"
            );
        }
    }
}

#[test]
fn shares_are_proportional_to_the_pool() {
    let memory = 8 * GIB_BYTES;
    let workers = detect_worker_count(8, memory);
    let pool = cache_pool_bytes(memory);
    let in_flight = in_flight_bytes(memory, workers);
    let rest = cache_remainder_bytes(memory, workers);
    let texture = share_of(rest, 35);
    assert!(texture > 0 && texture < rest, "单份份额必须落在余量内");
    assert_eq!(
        in_flight + rest,
        pool,
        "在飞预算加余量必须正好是预算池"
    );
    assert_eq!(
        in_flight,
        workers as u64 * IN_FLIGHT_PER_WORKER_BYTES,
        "8 GiB 机器上在飞预算必须按线程数满额下发"
    );
}

#[test]
fn pool_and_queue_follow_workers() {
    let config = detect_pool_config(8, 8 * GIB_BYTES);
    assert_eq!(config.threads, 6, "8 核留四分之一给主线程");
    let dual = detect_pool_config(2, 7623 * 1024 * 1024);
    assert_eq!(dual.threads, 2, "7.6 G 双核必须两条渲染线程并行");
    assert_eq!(config.queue_capacity, config.threads * QUEUE_PER_WORKER);
    assert_eq!(
        detect_queue_capacity(5),
        5 * QUEUE_PER_WORKER,
        "队列深度随线程数线性缩放"
    );
    let starved = detect_pool_config(16, GIB_BYTES / 2);
    assert_eq!(starved.threads, 1, "极小内存只允许一条渲染线程");
}

#[test]
fn scheduler_config_matches_the_detector() {
    let config = detect_scheduler_config(16, 8 * GIB_BYTES);
    assert_eq!(config.workers, 8, "16 核 8 G 内存按内存上限收缩到 8");
    assert_eq!(config.queue_capacity, 8 * QUEUE_PER_WORKER);
    assert_eq!(config.task_timeout, Duration::from_secs(30));
    assert_eq!(
        config.texture_capacity(),
        config.texture_bytes,
        "纹理容量必须直接取预算"
    );
    let tiny = detect_scheduler_config(1, GIB_BYTES / 2);
    assert_eq!(tiny.workers, MIN_WORKERS);
    assert_eq!(tiny.queue_capacity, MIN_WORKERS * QUEUE_PER_WORKER);
}

#[test]
fn plan_aggregates_every_component() {
    let plan = detect_plan(8, 8 * GIB_BYTES);
    assert_eq!(plan.pool, detect_pool_config(8, 8 * GIB_BYTES));
    assert_eq!(plan.scheduler, detect_scheduler_config(8, 8 * GIB_BYTES));
    assert_eq!(
        plan.surface_cache_bytes,
        share_of(
            cache_remainder_bytes(8 * GIB_BYTES, detect_worker_count(8, 8 * GIB_BYTES)),
            25
        )
    );
    assert!(plan.card_bytes > 0 && plan.scaled_bytes > 0 && plan.skia_bytes > 0);
}

#[test]
fn meminfo_total_is_parsed_with_fallback() {
    let sample = "MemTotal:       16384000 kB\nMemFree:         1234 kB\n";
    assert_eq!(parse_meminfo_total(sample), Some(16384000 * 1024));
    assert_eq!(
        parse_meminfo_total("MemFree: 10 kB\nMemTotal: 2048 kB\n"),
        Some(2048 * 1024)
    );
    assert_eq!(parse_meminfo_total("MemFree: 10 kB\n"), None);
    assert_eq!(parse_meminfo_total(""), None);
    assert_eq!(parse_meminfo_total("MemTotal: abc kB\n"), None);
}
