use aurorix_core::Scene;
use dashmap::DashMap;

pub const PASSIVE_MAX_USES: u8 = 5;

pub const PASSIVE_SLOTS: usize = 16;

pub const PASSIVE_TTL_GROUP_MINUTES: i64 = 59;

pub const PASSIVE_TTL_C2C_MINUTES: i64 = 59;

pub const PASSIVE_EVENT_MINUTES: i64 = 5;

pub const PASSIVE_TTL_CHANNEL_MINUTES: i64 = 5;

pub const SECONDS_PER_MINUTE: i64 = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AnchorKind {
    Message,
    Event,
}

impl AnchorKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Message => "msg",
            Self::Event => "event",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "msg" => Some(Self::Message),
            "event" => Some(Self::Event),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnchorRecord {
    pub scene: Scene,
    pub conv: String,
    pub kind: AnchorKind,
    pub anchor_id: String,
    pub event_id: String,
    pub expires_at: i64,
    pub used: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claim {
    pub kind: AnchorKind,
    pub anchor_id: String,
    pub event_id: String,
    pub seq: u32,
}

pub trait AnchorJournal: Send + Sync {
    fn absorb(&self, record: AnchorRecord);
}

#[derive(Debug, Clone)]
struct Slot {
    kind: AnchorKind,
    id: Box<str>,
    event_id: Box<str>,
    expires_at: i64,
    used: u8,
}

impl Slot {
    fn new(kind: AnchorKind, id: &str, event_id: &str, expires_at: i64, used: u8) -> Self {
        Self {
            kind,
            id: Box::from(id),
            event_id: Box::from(event_id),
            expires_at,
            used,
        }
    }

    fn matches(&self, kind: AnchorKind, id: &str) -> bool {
        self.kind == kind && self.id.as_ref() == id
    }

    fn live(&self, now: i64) -> bool {
        self.used < PASSIVE_MAX_USES && self.expires_at > now
    }

    fn record(&self, scene: Scene, conv: &str) -> AnchorRecord {
        AnchorRecord {
            scene,
            conv: conv.to_string(),
            kind: self.kind,
            anchor_id: self.id.to_string(),
            event_id: self.event_id.to_string(),
            expires_at: self.expires_at,
            used: self.used,
        }
    }
}

#[derive(Debug, Default)]
struct Bucket {
    slots: Vec<Slot>,
}

impl Bucket {
    fn with_capacity() -> Self {
        Self {
            slots: Vec::with_capacity(PASSIVE_SLOTS),
        }
    }

    fn prune(&mut self, now: i64) {
        self.slots.retain(|slot| slot.live(now));
    }

    fn store(&mut self, slot: Slot, now: i64) {
        if let Some(existing) = self
            .slots
            .iter_mut()
            .find(|existing| existing.matches(slot.kind, slot.id.as_ref()))
        {
            existing.expires_at = existing.expires_at.max(slot.expires_at);
            existing.used = existing.used.max(slot.used);
            if existing.event_id.is_empty() && !slot.event_id.is_empty() {
                existing.event_id = slot.event_id;
            }
            return;
        }
        if self.slots.len() < PASSIVE_SLOTS {
            self.slots.push(slot);
            return;
        }
        self.prune(now);
        if self.slots.len() < PASSIVE_SLOTS {
            self.slots.push(slot);
            return;
        }
        let victim = self.eviction_index();
        self.slots[victim] = slot;
    }

    fn record(&self, scene: Scene, conv: &str, kind: AnchorKind, id: &str) -> Option<AnchorRecord> {
        self.slots
            .iter()
            .find(|slot| slot.matches(kind, id))
            .map(|slot| slot.record(scene, conv))
    }

    fn eviction_index(&self) -> usize {
        let mut victim = 0;
        for index in 1..self.slots.len() {
            let slot = &self.slots[index];
            let held = &self.slots[victim];
            if slot.used > held.used
                || (slot.used == held.used && slot.expires_at < held.expires_at)
            {
                victim = index;
            }
        }
        victim
    }

    fn claim_index(&self) -> Option<usize> {
        let mut picked: Option<usize> = None;
        for index in 0..self.slots.len() {
            picked = match picked {
                None => Some(index),
                Some(current) => {
                    let slot = &self.slots[index];
                    let held = &self.slots[current];
                    let better = slot.used > held.used
                        || (slot.used == held.used && slot.expires_at < held.expires_at);
                    Some(match better {
                        true => index,
                        false => current,
                    })
                }
            };
        }
        picked
    }
}

#[derive(Debug)]
pub struct AnchorPool {
    group: DashMap<Box<str>, Bucket>,
    c2c: DashMap<Box<str>, Bucket>,
    group_ttl_minutes: i64,
    c2c_ttl_minutes: i64,
}

impl Default for AnchorPool {
    fn default() -> Self {
        Self::new()
    }
}

impl AnchorPool {
    pub fn new() -> Self {
        Self::with_ttl(PASSIVE_TTL_GROUP_MINUTES, PASSIVE_TTL_C2C_MINUTES)
    }

    pub fn with_ttl(group_ttl_minutes: i64, c2c_ttl_minutes: i64) -> Self {
        Self {
            group: DashMap::new(),
            c2c: DashMap::new(),
            group_ttl_minutes: group_ttl_minutes.max(1),
            c2c_ttl_minutes: c2c_ttl_minutes.max(1),
        }
    }

    fn ttl_seconds(&self, scene: Scene) -> Option<i64> {
        let minutes = match scene {
            Scene::Group => self.group_ttl_minutes,
            Scene::C2c => self.c2c_ttl_minutes,
            Scene::Channel | Scene::Dm => return None,
        };
        Some(minutes * SECONDS_PER_MINUTE)
    }

    fn map(&self, scene: Scene) -> Option<&DashMap<Box<str>, Bucket>> {
        match scene {
            Scene::Group => Some(&self.group),
            Scene::C2c => Some(&self.c2c),
            Scene::Channel | Scene::Dm => None,
        }
    }

    fn bucket_for<'a>(
        &self,
        map: &'a DashMap<Box<str>, Bucket>,
        conv: &str,
    ) -> Option<dashmap::mapref::one::RefMut<'a, Box<str>, Bucket>> {
        map.get_mut(conv)
    }

    pub fn push(
        &self,
        scene: Scene,
        conv: &str,
        kind: AnchorKind,
        anchor_id: &str,
        event_id: &str,
        now: i64,
    ) -> Option<AnchorRecord> {
        if conv.is_empty() || anchor_id.is_empty() {
            return None;
        }
        let ttl = self.ttl_seconds(scene)?;
        let map = self.map(scene)?;
        let expires_at = now
            + match kind {
                AnchorKind::Event => ttl.min(PASSIVE_EVENT_MINUTES * SECONDS_PER_MINUTE),
                AnchorKind::Message => ttl,
            };
        let slot = Slot::new(kind, anchor_id, event_id, expires_at, 0);
        if let Some(mut bucket) = self.bucket_for(map, conv) {
            bucket.store(slot, now);
            return bucket.record(scene, conv, kind, anchor_id);
        }
        let mut bucket = Bucket::with_capacity();
        bucket.store(slot, now);
        let record = bucket.record(scene, conv, kind, anchor_id);
        map.insert(Box::from(conv), bucket);
        record
    }

    pub fn claim(&self, scene: Scene, conv: &str, now: i64) -> Option<(Claim, AnchorRecord)> {
        if conv.is_empty() {
            return None;
        }
        let ttl = self.ttl_seconds(scene)?;
        let map = self.map(scene)?;
        let mut bucket = map.get_mut(conv)?;
        bucket.prune(now);
        let index = bucket.claim_index()?;
        let slot = &mut bucket.slots[index];
        slot.used += 1;
        let event_fresh = match slot.kind {
            AnchorKind::Event => true,
            AnchorKind::Message => {
                slot.expires_at - now >= ttl - PASSIVE_EVENT_MINUTES * SECONDS_PER_MINUTE
            }
        };
        let claim = Claim {
            kind: slot.kind,
            anchor_id: slot.id.to_string(),
            event_id: match event_fresh {
                true => slot.event_id.to_string(),
                false => String::new(),
            },
            seq: u32::from(slot.used),
        };
        let record = slot.record(scene, conv);
        Some((claim, record))
    }

    pub fn invalidate(
        &self,
        scene: Scene,
        conv: &str,
        kind: AnchorKind,
        anchor_id: &str,
    ) -> Option<AnchorRecord> {
        let map = self.map(scene)?;
        let mut bucket = map.get_mut(conv)?;
        let slot = bucket
            .slots
            .iter_mut()
            .find(|slot| slot.matches(kind, anchor_id))?;
        slot.used = PASSIVE_MAX_USES;
        Some(slot.record(scene, conv))
    }

    pub fn restore(&self, records: impl IntoIterator<Item = AnchorRecord>, now: i64) -> usize {
        let mut kept = 0usize;
        for record in records {
            if record.conv.is_empty() || record.anchor_id.is_empty() {
                continue;
            }
            let Some(map) = self.map(record.scene) else {
                continue;
            };
            let Some(ttl) = self.ttl_seconds(record.scene) else {
                continue;
            };
            if record.expires_at <= now || record.expires_at > now + ttl {
                continue;
            }
            let slot = Slot::new(
                record.kind,
                record.anchor_id.as_str(),
                record.event_id.as_str(),
                record.expires_at,
                record.used,
            );
            kept += 1;
            if let Some(mut bucket) = map.get_mut(record.conv.as_str()) {
                bucket.store(slot, now);
                continue;
            }
            let mut bucket = Bucket::with_capacity();
            bucket.store(slot, now);
            map.insert(Box::from(record.conv.as_str()), bucket);
        }
        kept
    }

    pub fn retain(&self, now: i64) -> usize {
        let mut dropped = 0;
        for map in [&self.group, &self.c2c] {
            map.retain(|_, bucket| {
                bucket.prune(now);
                let empty = bucket.slots.is_empty();
                if empty {
                    dropped += 1;
                }
                !empty
            });
        }
        dropped
    }

    pub fn conversations(&self, scene: Scene) -> usize {
        match self.map(scene) {
            Some(map) => map.len(),
            None => 0,
        }
    }

    pub fn live(&self, scene: Scene, conv: &str, now: i64) -> usize {
        let Some(map) = self.map(scene) else {
            return 0;
        };
        let Some(bucket) = map.get(conv) else {
            return 0;
        };
        bucket.slots.iter().filter(|slot| slot.live(now)).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_700_000_000;

    fn pool() -> AnchorPool {
        AnchorPool::new()
    }

    fn claimed(pool: &AnchorPool, conv: &str, now: i64) -> Option<Claim> {
        pool.claim(Scene::Group, conv, now).map(|(claim, _)| claim)
    }

    fn message(pool: &AnchorPool, conv: &str, msg_id: &str, now: i64) -> Option<AnchorRecord> {
        pool.push(Scene::Group, conv, AnchorKind::Message, msg_id, "e", now)
    }

    #[test]
    fn claim_walks_the_sequence_up_to_five_then_moves_on() {
        let pool = pool();
        message(&pool, "g1", "m1", NOW).expect("入库");
        let mut seqs = Vec::new();
        for _ in 0..PASSIVE_MAX_USES {
            seqs.push(claimed(&pool, "g1", NOW).expect("还有额度").seq);
        }
        assert_eq!(seqs, vec![1, 2, 3, 4, 5], "msg_seq 必须 1 起且不重复");
        assert!(claimed(&pool, "g1", NOW).is_none(), "用完必须给不出锚点");
        assert_eq!(pool.live(Scene::Group, "g1", NOW), 0);
    }

    #[test]
    fn claim_drains_the_soonest_deadline_before_touching_the_fresh_one() {
        let pool = pool();
        message(&pool, "g1", "old", NOW - 60).expect("入库");
        message(&pool, "g1", "new", NOW).expect("入库");
        for expected in 1..=PASSIVE_MAX_USES {
            let claim = claimed(&pool, "g1", NOW).expect("有锚点");
            assert_eq!(claim.anchor_id, "old", "快过期的先抽干, 新的留到后面");
            assert_eq!(claim.seq, u32::from(expected));
        }
        let next = claimed(&pool, "g1", NOW).expect("old 抽干后轮到 new");
        assert_eq!(next.anchor_id, "new");
        assert_eq!(next.seq, 1, "换锚点必须从 seq=1 重新开始");
    }

    #[test]
    fn expired_and_spent_slots_are_never_claimed() {
        let pool = pool();
        message(&pool, "g1", "stale", NOW).expect("入库");
        let ttl = PASSIVE_TTL_GROUP_MINUTES * SECONDS_PER_MINUTE;
        assert!(claimed(&pool, "g1", NOW + ttl + 1).is_none(), "过期必须消失");
        assert_eq!(pool.live(Scene::Group, "g1", NOW + ttl + 1), 0);
    }

    #[test]
    fn a_full_bucket_evicts_the_most_used_slot() {
        let pool = pool();
        for index in 0..PASSIVE_SLOTS {
            let msg_id = format!("m{index}");
            message(&pool, "g1", msg_id.as_str(), NOW).expect("入库");
        }
        assert_eq!(pool.live(Scene::Group, "g1", NOW), PASSIVE_SLOTS);
        for _ in 0..PASSIVE_MAX_USES {
            let _ = claimed(&pool, "g1", NOW);
        }
        message(&pool, "g1", "fresh", NOW).expect("入库");
        assert_eq!(
            pool.live(Scene::Group, "g1", NOW),
            PASSIVE_SLOTS,
            "满了以后仍是满的, 不能越界增长"
        );
        let mut drained = 0usize;
        while claimed(&pool, "g1", NOW).is_some() {
            drained += 1;
            assert!(
                drained <= PASSIVE_SLOTS * usize::from(PASSIVE_MAX_USES),
                "额度必须有界"
            );
        }
        assert_eq!(
            drained,
            PASSIVE_SLOTS * usize::from(PASSIVE_MAX_USES),
            "被抽干的槽让位给新锚点, 总额度仍是 16×5"
        );
    }

    #[test]
    fn group_and_private_pools_never_mix() {
        let pool = pool();
        message(&pool, "same", "m1", NOW).expect("入库");
        assert!(pool.claim(Scene::C2c, "same", NOW).is_none(), "私聊池必须为空");
        pool.push(Scene::C2c, "same", AnchorKind::Message, "m2", "e", NOW)
            .expect("入库");
        let group = claimed(&pool, "same", NOW).expect("群聊有锚点");
        assert_eq!(group.anchor_id, "m1");
        let private = pool
            .claim(Scene::C2c, "same", NOW)
            .map(|(claim, _)| claim.anchor_id);
        assert_eq!(private, Some(String::from("m2")), "两个池互不串台");
    }

    #[test]
    fn channel_scene_is_out_of_scope() {
        let pool = pool();
        assert!(
            pool.push(Scene::Channel, "ch1", AnchorKind::Message, "m1", "e", NOW)
                .is_none(),
            "频道不走被动池"
        );
        assert!(pool.claim(Scene::Channel, "ch1", NOW).is_none());
        assert_eq!(pool.conversations(Scene::Channel), 0);
    }

    #[test]
    fn invalidate_burns_the_rest_of_the_budget() {
        let pool = pool();
        message(&pool, "g1", "m1", NOW).expect("入库");
        let burned = pool
            .invalidate(Scene::Group, "g1", AnchorKind::Message, "m1")
            .expect("必须找到");
        assert_eq!(burned.used, PASSIVE_MAX_USES);
        assert!(claimed(&pool, "g1", NOW).is_none(), "作废后不能再被抽到");
    }

    #[test]
    fn message_and_event_anchors_live_side_by_side() {
        let pool = pool();
        message(&pool, "g1", "m1", NOW).expect("入库");
        pool.push(Scene::Group, "g1", AnchorKind::Event, "evt1", "", NOW)
            .expect("入库");
        assert_eq!(pool.live(Scene::Group, "g1", NOW), 2, "两种锚点互不覆盖");
        for _ in 0..PASSIVE_MAX_USES {
            let claim = claimed(&pool, "g1", NOW).expect("有锚点");
            assert_eq!(claim.anchor_id, "evt1", "事件锚点 5 分钟先死, 所以先抽干它");
            assert_eq!(claim.kind, AnchorKind::Event);
        }
        let second = claimed(&pool, "g1", NOW).expect("事件锚点抽干后轮到消息锚点");
        assert_eq!(second.anchor_id, "m1");
        assert_eq!(second.kind, AnchorKind::Message, "消息锚点要带出自己的类型");
        assert_eq!(
            second.seq, 1,
            "消息锚点有自己的 5 次额度, 不与事件锚点共享"
        );
    }

    #[test]
    fn restore_keeps_progress_and_rejects_garbage() {
        let pool = pool();
        let kept = pool.restore(
            [
                AnchorRecord {
                    scene: Scene::Group,
                    conv: String::from("g1"),
                    kind: AnchorKind::Message,
                    anchor_id: String::from("m1"),
                    event_id: String::from("e1"),
                    expires_at: NOW + 60,
                    used: 3,
                },
                AnchorRecord {
                    scene: Scene::Group,
                    conv: String::from("g2"),
                    kind: AnchorKind::Message,
                    anchor_id: String::from("m2"),
                    event_id: String::from("e2"),
                    expires_at: NOW + 59 * SECONDS_PER_MINUTE + SECONDS_PER_MINUTE,
                    used: 0,
                },
                AnchorRecord {
                    scene: Scene::Channel,
                    conv: String::from("ch1"),
                    kind: AnchorKind::Message,
                    anchor_id: String::from("m9"),
                    event_id: String::new(),
                    expires_at: NOW + 60,
                    used: 0,
                },
                AnchorRecord {
                    scene: Scene::Group,
                    conv: String::new(),
                    kind: AnchorKind::Message,
                    anchor_id: String::from("bad"),
                    event_id: String::new(),
                    expires_at: NOW + 60,
                    used: 0,
                },
            ],
            NOW,
        );
        assert_eq!(kept, 1, "超出本地 TTL 的旧锚点必须丢掉, 不能带进池里");
        let claim = claimed(&pool, "g1", NOW).expect("重启后要能立刻被动回复");
        assert_eq!(claim.seq, 4, "used=3 说明已经发过 3 条");
        assert_eq!(pool.live(Scene::Group, "g1", NOW), 1);
        assert_eq!(pool.conversations(Scene::Group), 1, "脏记录必须被丢掉");
        assert!(claimed(&pool, "g2", NOW).is_none(), "过期锚点不能复活");
    }

    #[test]
    fn passive_ttl_stays_inside_the_msg_id_window() {
        assert!(
            PASSIVE_TTL_GROUP_MINUTES * SECONDS_PER_MINUTE < 60 * SECONDS_PER_MINUTE,
            "群聊 msg_id 窗口是 60 分钟, 池里不能留更老的锚点"
        );
        assert!(
            PASSIVE_TTL_C2C_MINUTES * SECONDS_PER_MINUTE < 60 * SECONDS_PER_MINUTE,
            "私聊同理"
        );
        let event = PASSIVE_EVENT_MINUTES * SECONDS_PER_MINUTE;
        let message = PASSIVE_TTL_GROUP_MINUTES * SECONDS_PER_MINUTE;
        assert!(event < message, "event_id 只有 5 分钟, 必须比 msg_id 先死");
    }

    #[test]
    fn stale_message_anchors_drop_the_event_id_and_keep_the_msg_id() {
        let pool = pool();
        message(&pool, "g1", "m1", NOW).expect("入库");
        let fresh = claimed(&pool, "g1", NOW).expect("有锚点");
        assert_eq!(fresh.event_id, "e", "5 分钟内的 event_id 可以带");
        let later = NOW + 6 * SECONDS_PER_MINUTE;
        let stale = claimed(&pool, "g1", later).expect("msg_id 还在窗口里");
        assert_eq!(stale.anchor_id, "m1", "msg_id 60 分钟内仍可复用");
        assert!(
            stale.event_id.is_empty(),
            "过了 5 分钟必须摘掉 event_id, 否则平台判事件无效"
        );
    }

    #[test]
    fn event_anchors_die_with_the_event_window() {
        let pool = pool();
        pool.push(Scene::Group, "g1", AnchorKind::Event, "evt1", "", NOW)
            .expect("入库");
        let ttl = PASSIVE_EVENT_MINUTES * SECONDS_PER_MINUTE;
        assert_eq!(pool.live(Scene::Group, "g1", NOW + ttl - 1), 1);
        assert!(
            claimed(&pool, "g1", NOW + ttl + 1).is_none(),
            "event_id 只有 5 分钟, 过期的事件锚点不能再被抽到"
        );
    }

    #[test]
    fn ttl_is_configurable_per_scene() {
        let pool = AnchorPool::with_ttl(1, 30);
        message(&pool, "g1", "m1", NOW).expect("入库");
        pool.push(Scene::C2c, "u1", AnchorKind::Message, "m2", "e", NOW)
            .expect("入库");
        assert_eq!(pool.live(Scene::Group, "g1", NOW + 61), 0);
        assert_eq!(pool.live(Scene::C2c, "u1", NOW + 61), 1);
    }

    #[test]
    fn retain_drops_idle_conversations_only() {
        let pool = pool();
        message(&pool, "g1", "m1", NOW).expect("入库");
        message(&pool, "g2", "m2", NOW).expect("入库");
        let ttl = PASSIVE_TTL_GROUP_MINUTES * SECONDS_PER_MINUTE;
        assert_eq!(pool.retain(NOW), 0, "还没过期不该删");
        assert_eq!(pool.retain(NOW + ttl + 1), 2, "过期会话必须回收");
        assert_eq!(pool.conversations(Scene::Group), 0);
    }

    #[test]
    fn repeated_push_keeps_the_consumed_counter() {
        let pool = pool();
        message(&pool, "g1", "m1", NOW).expect("入库");
        let _ = claimed(&pool, "g1", NOW);
        let again = message(&pool, "g1", "m1", NOW + 10).expect("入库");
        assert_eq!(again.used, 1, "同一锚点再入站不能把 used 归零");
        assert_eq!(
            again.expires_at,
            NOW + 10 + PASSIVE_TTL_GROUP_MINUTES * SECONDS_PER_MINUTE,
            "过期时间只能往后推"
        );
    }
}
