use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use aurorix_core::Scene;
use chrono::{DateTime, Utc};
use sqlx::PgPool;

use crate::batch::InboxBatch;
use crate::error::DbResult;

pub const MAX_PER_CONVERSATION: i64 = 500;

pub const MAX_AGE_DAYS: i64 = 90;

pub const TRIM_BATCH_ROWS: i64 = 2048;

pub const TRIM_SWEEP_PASSES: usize = 8;

pub const PREVIEW_RUNES: usize = 60;

pub const DEFAULT_PAGE_SIZE: i64 = 50;

pub const MAX_PAGE_SIZE: i64 = 200;
pub type MessageRow = (i64, String, String, String, String, String, String, i64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Inbound,
    Outbound,
}

impl Direction {
    pub const fn as_str(self) -> &'static str {
        match self {
            Direction::Inbound => "in",
            Direction::Outbound => "out",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw {
            "out" => Direction::Outbound,
            _ => Direction::Inbound,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conversation {
    pub id: String,
    pub kind: Scene,
    pub name: String,
    pub last_at: Option<DateTime<Utc>>,
    pub last_preview: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub id: i64,
    pub conv_id: String,
    pub kind: Scene,
    pub direction: Direction,
    pub sender_id: String,
    pub sender_name: String,
    pub content: String,
    pub platform_id: String,
    pub created_at: DateTime<Utc>,
}

pub const INSERT_MESSAGE: &str = "INSERT INTO inbox_messages (conv_id, direction, sender_id, sender_name, content, platform_msg_id, created_at)\n\t\t VALUES ($1, $2, $3, $4, $5, $6, $7)";

pub const UPSERT_CONVERSATION: &str = "INSERT INTO inbox_conversations (id, kind, name, last_at, last_preview) VALUES ($1, $2, '', $3, $4)\n\t\t ON CONFLICT (id) DO UPDATE SET\n\t\t   kind = excluded.kind,\n\t\t   last_at = GREATEST(inbox_conversations.last_at, excluded.last_at),\n\t\t   last_preview = CASE\n\t\t     WHEN excluded.last_at >= inbox_conversations.last_at THEN excluded.last_preview\n\t\t     ELSE inbox_conversations.last_preview END";

pub const SELECT_CONVERSATIONS: &str =
    "SELECT id, kind, name, last_at, last_preview FROM inbox_conversations ORDER BY last_at DESC, id";

pub const SELECT_CONVERSATIONS_PAGE: &str = "SELECT id, kind, name, last_at, last_preview FROM inbox_conversations ORDER BY last_at DESC, id LIMIT $1 OFFSET $2";
pub const SELECT_CONVERSATIONS_FILTERED: &str = "SELECT id, kind, name, last_at, last_preview FROM inbox_conversations WHERE $1 = '' OR name ILIKE $1 OR id ILIKE $1 ORDER BY last_at DESC, id LIMIT $2 OFFSET $3";

pub const COUNT_CONVERSATIONS_FILTERED: &str =
    "SELECT COUNT(*) FROM inbox_conversations WHERE $1 = '' OR name ILIKE $1 OR id ILIKE $1";

pub const SELECT_CONVERSATION: &str =
    "SELECT id, kind, name, last_at, last_preview FROM inbox_conversations WHERE id = $1";

pub const UPDATE_NAME: &str =
    "UPDATE inbox_conversations SET name = $1 WHERE id = $2 AND name IS DISTINCT FROM $1";

pub const SELECT_NAME: &str = "SELECT name FROM inbox_conversations WHERE id = $1";

pub const TRIM_AGE_BATCH: &str = "DELETE FROM inbox_messages WHERE id IN (\n\t\t   SELECT id FROM inbox_messages WHERE created_at < $1 ORDER BY id LIMIT $2)";

pub const TRIM_DIRTY_CONVERSATIONS: &str = "DELETE FROM inbox_messages\n\t\t WHERE id IN (\n\t\t   SELECT id FROM (\n\t\t     SELECT id, row_number() OVER (PARTITION BY conv_id ORDER BY id DESC) AS rank\n\t\t     FROM inbox_messages WHERE conv_id = ANY($1::text[])\n\t\t   ) ranked WHERE rank > $2)";

pub const INBOX_MESSAGES_UNNEST: &str = "INSERT INTO inbox_messages (conv_id, direction, sender_id, sender_name, content, platform_msg_id, created_at)\n\t\tSELECT * FROM UNNEST($1::text[], $2::text[], $3::text[], $4::text[], $5::text[], $6::text[], $7::bigint[])";

pub const INBOX_CONVERSATIONS_UNNEST: &str = "INSERT INTO inbox_conversations (id, kind, name, last_at, last_preview)\n\t\tSELECT id, kind, '', last_at, last_preview\n\t\tFROM UNNEST($1::text[], $2::text[], $3::bigint[], $4::text[]) AS merged (id, kind, last_at, last_preview)\n\t\tON CONFLICT (id) DO UPDATE SET\n\t\t\tkind = excluded.kind,\n\t\t\tlast_at = GREATEST(inbox_conversations.last_at, excluded.last_at),\n\t\t\tlast_preview = CASE\n\t\t\t\tWHEN excluded.last_at >= inbox_conversations.last_at THEN excluded.last_preview\n\t\t\t\tELSE inbox_conversations.last_preview END";

pub const SEED_FROM_STATS: &str = "INSERT INTO inbox_conversations (id, kind, name, last_at, last_preview)\n\t\t SELECT id, scene, name, 0, '' FROM stats_conversations\n\t\t ON CONFLICT (id) DO NOTHING";

#[derive(Debug, Clone)]
pub struct InboxStore {
    pool: PgPool,
}

impl InboxStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    pub async fn save(&self, message: &Message) -> DbResult<()> {
        let at = message.created_at.timestamp();
        let mut tx = self.pool.begin().await?;
        sqlx::query(INSERT_MESSAGE)
            .bind(&message.conv_id)
            .bind(message.direction.as_str())
            .bind(&message.sender_id)
            .bind(&message.sender_name)
            .bind(&message.content)
            .bind(&message.platform_id)
            .bind(at)
            .execute(&mut *tx)
            .await?;
        sqlx::query(UPSERT_CONVERSATION)
            .bind(&message.conv_id)
            .bind(message.kind.as_str())
            .bind(at)
            .bind(preview(&message.content))
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn write_batch(&self, batch: &InboxBatch) -> DbResult<usize> {
        if batch.is_empty() {
            return Ok(0);
        }
        let mut tx = self.pool.begin().await?;
        if !batch.messages.is_empty() {
            let mut conv_ids: Vec<&str> = Vec::with_capacity(batch.messages.len());
            let mut directions: Vec<&str> = Vec::with_capacity(batch.messages.len());
            let mut senders: Vec<&str> = Vec::with_capacity(batch.messages.len());
            let mut sender_names: Vec<&str> = Vec::with_capacity(batch.messages.len());
            let mut contents: Vec<&str> = Vec::with_capacity(batch.messages.len());
            let mut platform_ids: Vec<&str> = Vec::with_capacity(batch.messages.len());
            let mut created: Vec<i64> = Vec::with_capacity(batch.messages.len());
            for message in &batch.messages {
                conv_ids.push(message.conv_id.as_str());
                directions.push(message.direction.as_str());
                senders.push(message.sender_id.as_str());
                sender_names.push(message.sender_name.as_str());
                contents.push(message.content.as_str());
                platform_ids.push(message.platform_id.as_str());
                created.push(message.created_at.timestamp());
            }
            sqlx::query(INBOX_MESSAGES_UNNEST)
                .bind(&conv_ids)
                .bind(&directions)
                .bind(&senders)
                .bind(&sender_names)
                .bind(&contents)
                .bind(&platform_ids)
                .bind(&created)
                .execute(&mut *tx)
                .await?;
        }
        if !batch.conversations.is_empty() {
            let mut ids: Vec<&str> = Vec::with_capacity(batch.conversations.len());
            let mut kinds: Vec<&str> = Vec::with_capacity(batch.conversations.len());
            let mut last_at: Vec<i64> = Vec::with_capacity(batch.conversations.len());
            let mut previews: Vec<&str> = Vec::with_capacity(batch.conversations.len());
            for (conv_id, delta) in &batch.conversations {
                ids.push(conv_id.as_str());
                kinds.push(delta.kind.as_str());
                last_at.push(delta.last_at);
                previews.push(delta.last_preview.as_str());
            }
            sqlx::query(INBOX_CONVERSATIONS_UNNEST)
                .bind(&ids)
                .bind(&kinds)
                .bind(&last_at)
                .bind(&previews)
                .execute(&mut *tx)
                .await?;
        }

        tx.commit().await?;
        Ok(batch.rows())
    }

    pub async fn conversations(&self) -> DbResult<Vec<Conversation>> {
        let rows: Vec<(String, String, String, i64, String)> = sqlx::query_as(SELECT_CONVERSATIONS)
            .fetch_all(&self.pool)
            .await?;
        Ok(rows
            .into_iter()
            .map(|(id, kind, name, at, last_preview)| Conversation {
                id,
                kind: kind.parse().unwrap_or(Scene::Group),
                name,
                last_at: unix_time(at),
                last_preview,
            })
            .collect())
    }

    pub async fn conversations_page(&self, limit: i64, offset: i64) -> DbResult<Vec<Conversation>> {
        let limit = if limit <= 0 || limit > MAX_PAGE_SIZE {
            DEFAULT_PAGE_SIZE
        } else {
            limit
        };
        let offset = if offset < 0 { 0 } else { offset };
        let rows: Vec<(String, String, String, i64, String)> =
            sqlx::query_as(SELECT_CONVERSATIONS_PAGE)
                .bind(limit)
                .bind(offset)
                .fetch_all(&self.pool)
                .await?;
        Ok(rows
            .into_iter()
            .map(|(id, kind, name, at, last_preview)| Conversation {
                id,
                kind: kind.parse().unwrap_or(Scene::Group),
                name,
                last_at: unix_time(at),
                last_preview,
            })
            .collect())
    }

    pub async fn conversations_search(
        &self,
        query: &str,
        limit: i64,
        offset: i64,
    ) -> DbResult<(Vec<Conversation>, i64)> {
        let limit = if limit <= 0 || limit > MAX_PAGE_SIZE {
            DEFAULT_PAGE_SIZE
        } else {
            limit
        };
        let offset = if offset < 0 { 0 } else { offset };
        let pattern = like_pattern(query);
        let rows: Vec<(String, String, String, i64, String)> =
            sqlx::query_as(SELECT_CONVERSATIONS_FILTERED)
                .bind(&pattern)
                .bind(limit)
                .bind(offset)
                .fetch_all(&self.pool)
                .await?;
        let total: i64 = sqlx::query_scalar(COUNT_CONVERSATIONS_FILTERED)
            .bind(&pattern)
            .fetch_one(&self.pool)
            .await?;
        Ok((
            rows.into_iter().map(row_conversation).collect(),
            total.max(0),
        ))
    }

    pub async fn lookup(&self, conv_id: &str) -> DbResult<Option<Conversation>> {
        if conv_id.is_empty() {
            return Ok(None);
        }
        let row: Option<(String, String, String, i64, String)> =
            sqlx::query_as(SELECT_CONVERSATION)
                .bind(conv_id)
                .fetch_optional(&self.pool)
                .await?;
        Ok(row.map(|(id, kind, name, at, last_preview)| Conversation {
            id,
            kind: kind.parse().unwrap_or(Scene::Group),
            name,
            last_at: unix_time(at),
            last_preview,
        }))
    }

    pub async fn messages(&self, conv_id: &str, before: i64, limit: i64) -> DbResult<Vec<Message>> {
        if conv_id.is_empty() {
            return Ok(Vec::new());
        }
        let limit = if limit <= 0 || limit > MAX_PAGE_SIZE {
            DEFAULT_PAGE_SIZE
        } else {
            limit
        };
        let rows: Vec<MessageRow> = if before > 0 {
            sqlx::query_as(
                "SELECT id, conv_id, direction, sender_id, sender_name, content, platform_msg_id, created_at\n\t          FROM inbox_messages WHERE conv_id = $1 AND id < $2 ORDER BY id DESC LIMIT $3",
            )
            .bind(conv_id)
            .bind(before)
            .bind(limit)
            .fetch_all(&self.pool)
            .await?
        } else {
            sqlx::query_as(
                "SELECT id, conv_id, direction, sender_id, sender_name, content, platform_msg_id, created_at\n\t          FROM inbox_messages WHERE conv_id = $1 ORDER BY id DESC LIMIT $2",
            )
            .bind(conv_id)
            .bind(limit)
            .fetch_all(&self.pool)
            .await?
        };
        let kind = self
            .lookup(conv_id)
            .await
            .ok()
            .flatten()
            .map(|conv| conv.kind)
            .unwrap_or(Scene::Group);
        let mut messages: Vec<Message> = rows
            .into_iter()
            .map(
                |(id, conv_id, direction, sender_id, sender_name, content, platform_id, at)| {
                    Message {
                        id,
                        conv_id,
                        kind,
                        direction: Direction::parse(&direction),
                        sender_id,
                        sender_name,
                        content,
                        platform_id,
                        created_at: DateTime::<Utc>::from_timestamp(at, 0).unwrap_or_default(),
                    }
                },
            )
            .collect();
        messages.reverse();
        Ok(messages)
    }

    pub async fn set_name(&self, conv_id: &str, name: &str) -> DbResult<()> {
        if conv_id.is_empty() || name.trim().is_empty() {
            return Ok(());
        }
        sqlx::query(UPDATE_NAME)
            .bind(name)
            .bind(conv_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn name_of(&self, conv_id: &str) -> DbResult<String> {
        if conv_id.is_empty() {
            return Ok(String::new());
        }
        let name: Option<String> = sqlx::query_scalar(SELECT_NAME)
            .bind(conv_id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(name.unwrap_or_default())
    }

    pub async fn trim_expired(&self, cutoff: i64, limit: i64) -> DbResult<usize> {
        let limit = limit.max(1);
        let removed = sqlx::query(TRIM_AGE_BATCH)
            .bind(cutoff)
            .bind(limit)
            .execute(&self.pool)
            .await?
            .rows_affected();
        Ok(removed as usize)
    }

    pub async fn trim_conversations(&self, conv_ids: &[String], keep: i64) -> DbResult<usize> {
        if conv_ids.is_empty() {
            return Ok(0);
        }
        let removed = sqlx::query(TRIM_DIRTY_CONVERSATIONS)
            .bind(conv_ids)
            .bind(keep.max(0))
            .execute(&self.pool)
            .await?
            .rows_affected();
        Ok(removed as usize)
    }

    pub async fn seed(&self) -> DbResult<()> {
        sqlx::query(SEED_FROM_STATS).execute(&self.pool).await?;
        Ok(())
    }
}

#[derive(Debug, Default)]
pub struct DirtyConversations {
    dirty: Mutex<BTreeSet<Box<str>>>,
}

impl DirtyConversations {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn mark(&self, conv_id: &str) {
        if conv_id.is_empty() {
            return;
        }
        let mut slot = self
            .dirty
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !slot.contains(conv_id) {
            slot.insert(Box::from(conv_id));
        }
    }

    pub fn mark_all<'a>(&self, conv_ids: impl IntoIterator<Item = &'a str>) {
        let mut slot = self
            .dirty
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        for conv_id in conv_ids {
            if !conv_id.is_empty() && !slot.contains(conv_id) {
                slot.insert(Box::from(conv_id));
            }
        }
    }

    pub fn drain(&self) -> Vec<String> {
        let mut slot = self
            .dirty
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let taken = std::mem::take(&mut *slot);
        taken.into_iter().map(String::from).collect()
    }

    pub fn len(&self) -> usize {
        self.dirty
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TrimReport {
    pub conversations: usize,
    pub trimmed: usize,
    pub expired: usize,
}

impl TrimReport {
    pub fn is_empty(&self) -> bool {
        self.trimmed == 0 && self.expired == 0
    }
}

#[derive(Debug, Clone)]
pub struct InboxMaintenance {
    store: InboxStore,
    dirty: Arc<DirtyConversations>,
    per_conversation: i64,
    age_days: i64,
    batch_rows: i64,
}

impl InboxMaintenance {
    pub fn new(store: InboxStore, dirty: Arc<DirtyConversations>) -> Self {
        Self {
            store,
            dirty,
            per_conversation: MAX_PER_CONVERSATION,
            age_days: MAX_AGE_DAYS,
            batch_rows: TRIM_BATCH_ROWS,
        }
    }

    pub fn with_limits(mut self, per_conversation: i64, age_days: i64, batch_rows: i64) -> Self {
        self.per_conversation = per_conversation;
        self.age_days = age_days;
        self.batch_rows = batch_rows;
        self
    }

    pub fn dirty(&self) -> &Arc<DirtyConversations> {
        &self.dirty
    }

    pub async fn tick(&self) -> DbResult<TrimReport> {
        let mut report = TrimReport::default();
        let conversations = self.dirty.drain();
        if !conversations.is_empty() {
            report.conversations = conversations.len();
            match self
                .store
                .trim_conversations(&conversations, self.per_conversation)
                .await
            {
                Ok(trimmed) => report.trimmed = trimmed,
                Err(error) => {
                    self.dirty
                        .mark_all(conversations.iter().map(String::as_str));
                    return Err(error);
                }
            }
        }
        let cutoff = Utc::now().timestamp() - self.age_days * 86_400;
        for _ in 0..TRIM_SWEEP_PASSES {
            let removed = self.store.trim_expired(cutoff, self.batch_rows).await?;
            report.expired += removed;
            if (removed as i64) < self.batch_rows {
                break;
            }
        }
        Ok(report)
    }
}

fn unix_time(seconds: i64) -> Option<DateTime<Utc>> {
    if seconds <= 0 {
        return None;
    }
    DateTime::<Utc>::from_timestamp(seconds, 0)
}
fn row_conversation(row: (String, String, String, i64, String)) -> Conversation {
    let (id, kind, name, at, last_preview) = row;
    Conversation {
        id,
        kind: kind.parse().unwrap_or(Scene::Group),
        name,
        last_at: unix_time(at),
        last_preview,
    }
}

fn like_pattern(query: &str) -> String {
    let needle = query.trim();
    if needle.is_empty() {
        return String::new();
    }
    let mut out = String::with_capacity(needle.len() + 2);
    out.push('%');
    for ch in needle.chars() {
        if matches!(ch, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(ch);
    }
    out.push('%');
    out
}

pub fn preview(content: &str) -> String {
    let text = flatten_images(content);
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let runes: Vec<char> = collapsed.chars().collect();
    if runes.len() > PREVIEW_RUNES {
        let mut out: String = runes[..PREVIEW_RUNES].iter().collect();
        out.push('…');
        return out;
    }
    collapsed
}

fn flatten_images(content: &str) -> String {
    let mut out = String::with_capacity(content.len());
    let mut rest = content;
    while let Some(start) = rest.find("![") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(close) = after.find("](") else {
            out.push_str(&rest[start..]);
            return out;
        };
        let tail = &after[close + 2..];
        let Some(end) = tail.find(')') else {
            out.push_str(&rest[start..]);
            return out;
        };
        out.push_str("[图片]");
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_collapses_whitespace() {
        assert_eq!(preview("a \n\t b"), "a b");
    }

    #[test]
    fn preview_replaces_images_with_a_placeholder() {
        assert_eq!(preview("![图片](https://x/a.png)"), "[图片]");
        assert_eq!(
            preview("看图\n![shot](https://x/b.png) 好看"),
            "看图 [图片] 好看"
        );
        assert_eq!(preview("![alt] 不是图片"), "![alt] 不是图片");
    }
    #[test]
    fn preview_truncates_at_sixty_runes() {
        let long = "字".repeat(PREVIEW_RUNES + 5);
        let cut = preview(&long);
        assert_eq!(cut.chars().count(), PREVIEW_RUNES + 1);
        assert!(cut.ends_with('…'));
    }

    #[test]
    fn direction_round_trips() {
        assert_eq!(Direction::Inbound.as_str(), "in");
        assert_eq!(Direction::Outbound.as_str(), "out");
        assert_eq!(Direction::parse("out"), Direction::Outbound);
        assert_eq!(Direction::parse("in"), Direction::Inbound);
        assert_eq!(Direction::parse("bogus"), Direction::Inbound);
    }

    #[test]
    fn page_limits_match_go() {
        assert_eq!(DEFAULT_PAGE_SIZE, 50);
        assert_eq!(MAX_PAGE_SIZE, 200);
        assert_eq!(MAX_PER_CONVERSATION, 500);
        assert_eq!(MAX_AGE_DAYS, 90);
    }

    #[test]
    fn like_pattern_wraps_and_escapes_wildcards() {
        assert_eq!(like_pattern("  "), "");
        assert_eq!(like_pattern("abc"), "%abc%");
        assert_eq!(like_pattern("a%b_c\\d"), "%a\\%b\\_c\\\\d%");
    }

    #[test]
    fn conversation_search_sql_filters_on_name_and_id() {
        assert!(SELECT_CONVERSATIONS_FILTERED.contains("name ILIKE $1"));
        assert!(SELECT_CONVERSATIONS_FILTERED.contains("id ILIKE $1"));
        assert!(SELECT_CONVERSATIONS_FILTERED.contains("LIMIT $2 OFFSET $3"));
        assert!(COUNT_CONVERSATIONS_FILTERED.contains("COUNT(*)"));
    }

    #[test]
    fn schema_sql_keeps_identity_and_bigint_timestamps() {
        assert!(crate::schema::INBOX_MESSAGES.contains("GENERATED ALWAYS AS IDENTITY PRIMARY KEY"));
        assert!(crate::schema::INBOX_MESSAGES.contains("created_at      BIGINT NOT NULL"));
        assert!(
            UPSERT_CONVERSATION.contains("GREATEST(inbox_conversations.last_at, excluded.last_at)")
        );
    }

    #[test]
    fn unix_time_rejects_non_positive_seconds() {
        assert!(unix_time(0).is_none(), "0 秒应当视为没有时间");
        assert!(unix_time(-1).is_none(), "负数秒应当视为没有时间");
        let at = unix_time(1_700_000_000).expect("正数秒应当可解析");
        assert_eq!(at.timestamp(), 1_700_000_000);
    }

    #[test]
    fn preview_keeps_exactly_sixty_runes() {
        let exact = "字".repeat(PREVIEW_RUNES);
        let kept = preview(&exact);
        assert_eq!(kept, exact, "正好 60 个字符时不该截断");
        assert!(!kept.ends_with('…'), "正好 60 个字符时不该加省略号");
        let over = "字".repeat(PREVIEW_RUNES + 1);
        let cut = preview(&over);
        assert_eq!(
            cut.chars().count(),
            PREVIEW_RUNES + 1,
            "61 个字符应当保留 60 加省略号"
        );
        assert!(cut.ends_with('…'), "61 个字符时应当加省略号");
    }

    #[test]
    fn sql_text_keeps_latest_wins_and_trim_guards() {
        assert!(
            UPSERT_CONVERSATION.contains("WHEN excluded.last_at >= inbox_conversations.last_at"),
            "会话预览只在时间不落后时才覆盖"
        );
        assert!(
            TRIM_AGE_BATCH.contains("created_at < $1 ORDER BY id LIMIT $2"),
            "过期裁剪必须分批, 不能一次扫全表"
        );
        assert!(
            TRIM_DIRTY_CONVERSATIONS.contains("row_number() OVER (PARTITION BY conv_id ORDER BY id DESC)"),
            "会话裁剪只能落在脏会话上, 用窗口函数保留最近 N 条"
        );
        assert!(TRIM_DIRTY_CONVERSATIONS.contains("conv_id = ANY($1::text[])"));
        assert!(!TRIM_DIRTY_CONVERSATIONS.contains("GROUP BY"), "全表分组已被移除");
        assert!(INBOX_MESSAGES_UNNEST.contains("$7::bigint[]"));
        assert!(INBOX_CONVERSATIONS_UNNEST.contains("AS merged (id, kind, last_at, last_preview)"));
    }

    #[test]
    fn dirty_conversations_deduplicate_and_drain() {
        let dirty = DirtyConversations::new();
        assert!(dirty.is_empty());
        dirty.mark("g1");
        dirty.mark("g1");
        dirty.mark_all(["g2", "g1", ""]);
        assert_eq!(dirty.len(), 2, "同一会话只该记一次, 空 id 直接忽略");
        let drained = dirty.drain();
        assert_eq!(drained, vec!["g1".to_string(), "g2".to_string()]);
        assert!(dirty.is_empty(), "取走之后必须清空");
    }
}
