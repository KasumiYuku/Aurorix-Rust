use std::collections::BTreeMap;
use std::str::FromStr;

use aurorix_api::AnchorKind;
use aurorix_core::Scene;
use sqlx::PgPool;

use crate::batch::{BatchConfig, BatchFuture, BatchMerge, BatchSink, Batcher};
use crate::error::DbResult;

pub const ANCHORS_UNNEST: &str = "INSERT INTO passive_anchors (scene, kind, anchor_id, conv, event_id, expires_at, used)\n\t\tSELECT * FROM UNNEST($1::text[], $2::text[], $3::text[], $4::text[], $5::text[], $6::bigint[], $7::smallint[])\n\t\tON CONFLICT (scene, kind, anchor_id) DO UPDATE SET\n\t\t\tconv = EXCLUDED.conv,\n\t\t\tevent_id = CASE WHEN EXCLUDED.event_id <> '' THEN EXCLUDED.event_id ELSE passive_anchors.event_id END,\n\t\t\texpires_at = GREATEST(passive_anchors.expires_at, EXCLUDED.expires_at),\n\t\t\tused = GREATEST(passive_anchors.used, EXCLUDED.used)";

pub const ANCHORS_LOAD: &str = "SELECT scene, kind, anchor_id, conv, event_id, expires_at, used\n\t\tFROM passive_anchors\n\t\tWHERE expires_at > $1 AND used < $2\n\t\tORDER BY expires_at DESC\n\t\tLIMIT $3";

pub const ANCHORS_GC: &str = "DELETE FROM passive_anchors WHERE expires_at < $1";

pub const ANCHORS_LOAD_LIMIT: i64 = 65536;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnchorRow {
    pub conv: String,
    pub event_id: String,
    pub expires_at: i64,
    pub used: i16,
}

impl AnchorRow {
    pub fn new(conv: &str, event_id: &str, expires_at: i64, used: u8) -> Self {
        Self {
            conv: conv.to_string(),
            event_id: event_id.to_string(),
            expires_at,
            used: i16::from(used),
        }
    }

    fn merge(&mut self, other: &Self) {
        self.used = self.used.max(other.used);
        self.expires_at = self.expires_at.max(other.expires_at);
        if self.conv.is_empty() {
            self.conv.clone_from(&other.conv);
        }
        if self.event_id.is_empty() {
            self.event_id.clone_from(&other.event_id);
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AnchorBatch {
    pub rows: BTreeMap<(Scene, AnchorKind, String), AnchorRow>,
}

impl AnchorBatch {
    pub fn insert(&mut self, scene: Scene, kind: AnchorKind, anchor_id: &str, row: AnchorRow) {
        match self.rows.get_mut(&(scene, kind, anchor_id.to_string())) {
            Some(existing) => existing.merge(&row),
            None => {
                self.rows.insert((scene, kind, anchor_id.to_string()), row);
            }
        }
    }

    pub fn of(scene: Scene, kind: AnchorKind, anchor_id: &str, row: AnchorRow) -> Self {
        let mut batch = Self::default();
        batch.insert(scene, kind, anchor_id, row);
        batch
    }
}

impl BatchMerge for AnchorBatch {
    fn absorb(&mut self, other: Self) {
        for ((scene, kind, anchor_id), row) in other.rows {
            self.insert(scene, kind, &anchor_id, row);
        }
    }

    fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    fn rows(&self) -> usize {
        self.rows.len()
    }
}

#[derive(Debug, Clone)]
pub struct AnchorFlushSink {
    pool: PgPool,
}

impl AnchorFlushSink {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub fn pool(&self) -> &PgPool {
        &self.pool
    }
}

impl BatchSink<AnchorBatch> for AnchorFlushSink {
    fn flush_batch(&self, batch: AnchorBatch) -> BatchFuture<'_> {
        Box::pin(async move {
            let count = batch.rows.len();
            let mut scenes: Vec<&str> = Vec::with_capacity(count);
            let mut kinds: Vec<&str> = Vec::with_capacity(count);
            let mut ids: Vec<&str> = Vec::with_capacity(count);
            let mut convs: Vec<&str> = Vec::with_capacity(count);
            let mut event_ids: Vec<&str> = Vec::with_capacity(count);
            let mut expires: Vec<i64> = Vec::with_capacity(count);
            let mut used: Vec<i16> = Vec::with_capacity(count);
            for ((scene, kind, anchor_id), row) in &batch.rows {
                scenes.push(scene.as_str());
                kinds.push(kind.as_str());
                ids.push(anchor_id.as_str());
                convs.push(row.conv.as_str());
                event_ids.push(row.event_id.as_str());
                expires.push(row.expires_at);
                used.push(row.used);
            }
            sqlx::query(ANCHORS_UNNEST)
                .bind(&scenes)
                .bind(&kinds)
                .bind(&ids)
                .bind(&convs)
                .bind(&event_ids)
                .bind(&expires)
                .bind(&used)
                .execute(&self.pool)
                .await?;
            Ok(count)
        })
    }
}

pub type AnchorBatcher = Batcher<AnchorBatch, AnchorFlushSink>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedAnchor {
    pub scene: Scene,
    pub kind: AnchorKind,
    pub conv: String,
    pub anchor_id: String,
    pub event_id: String,
    pub expires_at: i64,
    pub used: u8,
}

#[derive(Debug, Clone)]
pub struct AnchorStore {
    pool: PgPool,
}

impl AnchorStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    pub async fn load_live(&self, now: i64, max_uses: u8) -> DbResult<Vec<LoadedAnchor>> {
        let rows: Vec<(String, String, String, String, String, i64, i16)> =
            sqlx::query_as(ANCHORS_LOAD)
                .bind(now)
                .bind(i16::from(max_uses))
                .bind(ANCHORS_LOAD_LIMIT)
                .fetch_all(&self.pool)
                .await?;
        let mut out: Vec<LoadedAnchor> = Vec::with_capacity(rows.len());
        for (scene, kind, anchor_id, conv, event_id, expires_at, used) in rows {
            let (Ok(scene), Some(kind)) = (
                Scene::from_str(scene.as_str()),
                AnchorKind::parse(kind.as_str()),
            ) else {
                continue;
            };
            out.push(LoadedAnchor {
                scene,
                kind,
                conv,
                anchor_id,
                event_id,
                expires_at,
                used: used.clamp(0, i16::from(max_uses)) as u8,
            });
        }
        Ok(out)
    }

    pub async fn gc(&self, now: i64) -> DbResult<u64> {
        let done = sqlx::query(ANCHORS_GC)
            .bind(now)
            .execute(&self.pool)
            .await?;
        Ok(done.rows_affected())
    }
}

pub fn anchor_batcher(pool: PgPool, config: BatchConfig) -> AnchorBatcher {
    Batcher::new(std::sync::Arc::new(AnchorFlushSink::new(pool)), config)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(conv: &str, expires_at: i64, used: u8) -> AnchorRow {
        AnchorRow::new(conv, "e1", expires_at, used)
    }

    #[test]
    fn merge_keeps_the_highest_counter_and_deadline() {
        let mut batch = AnchorBatch::of(Scene::Group, AnchorKind::Message, "m1", row("g1", 100, 1));
        batch.insert(Scene::Group, AnchorKind::Message, "m1", row("g1", 90, 3));
        batch.insert(Scene::Group, AnchorKind::Message, "m1", row("g1", 120, 2));
        let merged = batch
            .rows
            .get(&(Scene::Group, AnchorKind::Message, String::from("m1")))
            .expect("合并后必须保留");
        assert_eq!(merged.used, 3, "used 只能单调向上合并");
        assert_eq!(merged.expires_at, 120, "过期时间取更大值");
        assert_eq!(batch.rows(), 1, "同一 (scene, kind, anchor) 只占一行");
    }

    #[test]
    fn scenes_and_kinds_never_share_a_row() {
        let mut batch = AnchorBatch::of(Scene::Group, AnchorKind::Message, "m1", row("g1", 100, 1));
        batch.insert(Scene::C2c, AnchorKind::Message, "m1", row("u1", 100, 1));
        batch.insert(Scene::Group, AnchorKind::Event, "m1", row("g1", 100, 1));
        assert_eq!(batch.rows(), 3, "群聊/私聊/事件锚点必须分开落盘");
    }

    #[test]
    fn absorb_is_associative_on_counters() {
        let mut left =
            AnchorBatch::of(Scene::Group, AnchorKind::Message, "m1", row("g1", 100, 4));
        left.absorb(AnchorBatch::of(
            Scene::Group,
            AnchorKind::Message,
            "m1",
            row("g1", 80, 2),
        ));
        left.absorb(AnchorBatch::of(
            Scene::Group,
            AnchorKind::Message,
            "m1",
            AnchorRow {
                conv: String::new(),
                event_id: String::from("e9"),
                expires_at: 110,
                used: 1,
            },
        ));
        let merged = left
            .rows
            .get(&(Scene::Group, AnchorKind::Message, String::from("m1")))
            .expect("必须保留");
        assert_eq!(merged.used, 4);
        assert_eq!(merged.expires_at, 110);
        assert_eq!(merged.conv, "g1", "空回路不能覆盖已有会话");
        assert_eq!(
            merged.event_id, "e1",
            "已有 event_id 不能被后来的非空值覆盖"
        );
    }
}
