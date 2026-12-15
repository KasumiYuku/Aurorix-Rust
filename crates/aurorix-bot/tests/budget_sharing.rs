use std::sync::{Arc, Mutex};

use aurorix_api::{ApiError, Outbound, SendOutcome, MAX_PASSIVE_SEQ};
use aurorix_bot::{BotConfig, Logger, Pipeline, PipelineDeps, ReplyTransport, Stage};
use aurorix_core::{Scene, Target};
use aurorix_gateway::{BoxFuture, ProtocolEvent};
use aurorix_log::{Level, Options};
use aurorix_plugin::{
    CommandRegistry, CommandSpec, Invocation, Outgoing, PluginCommands, ReplyKind, Router,
};
use serde_json::json;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Attempt {
    msg_id: String,
    seq: Option<u32>,
    active: bool,
    failed: bool,
}

struct SeqTransport {
    attempts: Mutex<Vec<Attempt>>,
    fail_first: Mutex<usize>,
}

impl SeqTransport {
    fn new() -> Arc<Self> {
        Self::with_failures(0)
    }

    fn with_failures(fail_first: usize) -> Arc<Self> {
        Arc::new(Self {
            attempts: Mutex::new(Vec::new()),
            fail_first: Mutex::new(fail_first),
        })
    }

    fn attempts(&self) -> Vec<Attempt> {
        self.attempts
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    fn seqs(&self) -> Vec<Option<u32>> {
        self.attempts().iter().map(|attempt| attempt.seq).collect()
    }

    fn active(&self) -> Vec<bool> {
        self.attempts()
            .iter()
            .map(|attempt| attempt.active)
            .collect()
    }

    fn msg_ids(&self) -> Vec<String> {
        self.attempts()
            .iter()
            .map(|attempt| attempt.msg_id.clone())
            .collect()
    }

    fn should_fail(&self) -> bool {
        let mut left = self
            .fail_first
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if *left == 0 {
            return false;
        }
        *left -= 1;
        true
    }
}

impl ReplyTransport for SeqTransport {
    fn send<'a>(
        &'a self,
        target: &'a Target,
        message: &'a Outbound,
    ) -> BoxFuture<'a, Result<SendOutcome, ApiError>> {
        let seq = match &message.budget {
            Some(budget) if !message.anchor.empty() => budget.count().ok(),
            _ => None,
        };
        let active = seq.is_none();
        let failed = !active && self.should_fail();
        let attempt = Attempt {
            msg_id: message.anchor.msg_id.clone(),
            seq,
            active,
            failed,
        };
        self.attempts
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(attempt);
        if failed {
            return Box::pin(async move {
                Err(ApiError::ReplyBudgetExhausted {
                    limit: MAX_PASSIVE_SEQ,
                })
            });
        }
        let outcome = SendOutcome {
            message_id: Some(format!("out-{}", self.attempts().len())),
            audit_id: None,
            target: target.clone(),
            delivered_active: active,
            fallback: false,
        };
        Box::pin(async move { Ok(outcome) })
    }
}

fn logger() -> Arc<Logger> {
    Logger::new(Options::default().with_level(Level::Error))
}

fn registry() -> Arc<CommandRegistry> {
    let registry = CommandRegistry::new();
    registry.register_plugin(
        PluginCommands::new("demo", "示例插件").command(CommandSpec::new("burst").on(
            |invocation: Invocation| async move {
                for index in 1..=6 {
                    invocation
                        .send(Outgoing::new(
                            ReplyKind::Handler,
                            format!("第 {index} 条"),
                        ))
                        .await?;
                }
                Ok(None)
            },
        )),
    );
    Arc::new(registry)
}

fn single_registry() -> Arc<CommandRegistry> {
    let registry = CommandRegistry::new();
    registry.register_plugin(
        PluginCommands::new("demo", "示例插件")
            .command(
                CommandSpec::new("ping")
                    .on(|_: Invocation| async move { Ok(None) }),
            )
            .command(CommandSpec::new("burst").on(|invocation: Invocation| async move {
                invocation
                    .send(Outgoing::new(ReplyKind::Handler, String::from("一条")))
                    .await?;
                Ok(None)
            })),
    );
    Arc::new(registry)
}

fn pipeline_with(transport: Arc<SeqTransport>, registry: Arc<CommandRegistry>) -> Arc<Pipeline> {
    let deps = PipelineDeps::new(
        Arc::new(BotConfig::new("1000", "secret")),
        Arc::new(Router::new(registry)),
        transport,
        logger(),
    );
    Pipeline::new(deps)
}

fn pipeline(transport: Arc<SeqTransport>) -> Arc<Pipeline> {
    pipeline_with(transport, registry())
}

fn group_event(message_id: &str) -> ProtocolEvent {
    group_event_with(message_id, "/burst")
}

fn group_event_with(message_id: &str, content: &str) -> ProtocolEvent {
    ProtocolEvent {
        id: Some(format!("evt-{message_id}")),
        op: 0,
        event_type: Some(String::from("GROUP_AT_MESSAGE_CREATE")),
        seq: Some(2),
        data: json!({
            "id": message_id,
            "content": content,
            "group_openid": "g1",
            "author": {
                "member_openid": "u1",
                "username": "小明",
                "member_role": "member"
            }
        }),
        raw: String::new(),
    }
}

#[tokio::test]
async fn one_invocation_drains_a_single_anchor_then_degrades() {
    let transport = SeqTransport::new();
    let pipeline = pipeline(Arc::clone(&transport));
    let report = pipeline.handle(&group_event("m-burst")).await;
    assert_eq!(report.stage, Some(Stage::Handled));
    assert_eq!(
        transport.seqs(),
        vec![Some(1), Some(2), Some(3), Some(4), Some(5), None],
        "同一个锚点的 5 次额度必须按 seq 递增抽干, 第六条走主动"
    );
    assert_eq!(
        transport.active(),
        vec![false, false, false, false, false, true],
        "只有额度用光后的那条走主动通道"
    );
    assert_eq!(
        transport.msg_ids(),
        vec!["m-burst", "m-burst", "m-burst", "m-burst", "m-burst", ""],
        "前五条都要复用池里的同一个 msg_id"
    );
}

#[tokio::test]
async fn a_second_event_brings_a_second_anchor() {
    let transport = SeqTransport::new();
    let pipeline = pipeline(Arc::clone(&transport));
    pipeline.handle(&group_event("m-first")).await;
    pipeline.handle(&group_event("m-second")).await;
    let msg_ids = transport.msg_ids();
    assert_eq!(
        msg_ids,
        vec![
            "m-first", "m-first", "m-first", "m-first", "m-first", "", "m-second", "m-second",
            "m-second", "m-second", "m-second", ""
        ],
        "新入站消息带来新锚点, 每条锚点各自 5 次额度"
    );
}

#[tokio::test]
async fn a_dead_anchor_is_replaced_before_going_active() {
    let transport = SeqTransport::with_failures(1);
    let pipeline = pipeline_with(Arc::clone(&transport), single_registry());
    pipeline.handle(&group_event_with("m-old", "/ping")).await;
    pipeline.handle(&group_event_with("m-new", "/ping")).await;
    assert!(
        transport.attempts().is_empty(),
        "播种事件只记锚点, 不该发消息"
    );
    pipeline.handle(&group_event_with("m-trigger", "/burst")).await;
    let attempts = transport.attempts();
    assert_eq!(attempts.len(), 2, "只该有 2 次尝试: 一次失败一次补发");
    assert!(attempts[0].failed, "第一次领到的锚点被判失效");
    assert_eq!(attempts[0].msg_id, "m-old", "先抽快过期的锚点");
    assert!(!attempts[1].failed);
    assert_eq!(attempts[1].msg_id, "m-new", "必须换池里另一个锚点重发");
    assert_eq!(attempts[1].seq, Some(1), "新锚点从 seq=1 开始");
    assert!(!attempts[1].active, "重发必须仍是被动消息, 不能直接降级");
}

#[tokio::test]
async fn the_pool_never_shares_between_group_and_private() {
    let transport = SeqTransport::new();
    let pipeline = pipeline_with(Arc::clone(&transport), single_registry());
    pipeline.handle(&group_event("m-scope")).await;
    let pool = pipeline.anchor_pool();
    assert!(
        pool.claim(Scene::Group, "g1", 0).is_some(),
        "群聊池里必须有锚点"
    );
    assert!(
        pool.claim(Scene::C2c, "g1", 0).is_none(),
        "私聊池不能借用群聊锚点"
    );
}
