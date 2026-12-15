use std::sync::{Arc, Mutex};

use aurorix_api::{ApiError, Outbound, SendOutcome};
use aurorix_bot::{InteractionAck, Logger, ReplyTransport};
use aurorix_core::Target;
use aurorix_gateway::{BoxFuture, ProtocolEvent};
use aurorix_log::{Level, Options};
use serde_json::json;

struct AckTransport {
    acks: Mutex<Vec<String>>,
}

impl AckTransport {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            acks: Mutex::new(Vec::new()),
        })
    }

    fn acks(&self) -> Vec<String> {
        self.acks
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

impl ReplyTransport for AckTransport {
    fn send<'a>(
        &'a self,
        _target: &'a Target,
        _message: &'a Outbound,
    ) -> BoxFuture<'a, Result<SendOutcome, ApiError>> {
        Box::pin(async { Err(ApiError::Config(String::from("回执测试不发送消息"))) })
    }

    fn ack_interaction<'a>(&'a self, interaction_id: &'a str) -> BoxFuture<'a, Result<(), ApiError>> {
        self.acks
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(String::from(interaction_id));
        Box::pin(async { Ok(()) })
    }
}

fn ack(transport: Arc<AckTransport>) -> InteractionAck {
    InteractionAck::new(
        transport as Arc<dyn ReplyTransport>,
        Logger::new(Options::default().with_level(Level::Error)),
    )
}

fn click(interaction_id: &str) -> ProtocolEvent {
    ProtocolEvent {
        id: Some(String::from("ev-int")),
        op: 0,
        event_type: Some(String::from("INTERACTION_CREATE")),
        seq: Some(7),
        data: json!({
            "id": interaction_id,
            "type": 11,
            "scene": "group",
            "chat_type": 0,
            "group_openid": "g1",
            "data": {
                "type": 11,
                "resolved": {
                    "button_data": "50",
                    "button_id": "arcaea.score.best50",
                    "user_id": "u1"
                }
            }
        }),
        raw: String::new(),
    }
}

async fn wait_for(transport: &AckTransport, want: usize) -> Vec<String> {
    for _ in 0..200 {
        let seen = transport.acks();
        if seen.len() >= want {
            return seen;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    transport.acks()
}

#[tokio::test]
async fn interaction_is_acked_without_any_business_work() {
    let transport = AckTransport::new();
    let gate = ack(Arc::clone(&transport));
    assert!(gate.ack_now(&click("int-9")), "交互事件必须立刻回执");
    assert_eq!(wait_for(&transport, 1).await, vec![String::from("int-9")]);
}

#[tokio::test]
async fn message_events_never_touch_the_interaction_endpoint() {
    let transport = AckTransport::new();
    let gate = ack(Arc::clone(&transport));
    let mut event = click("int-9");
    event.event_type = Some(String::from("GROUP_AT_MESSAGE_CREATE"));
    event.data = json!({ "id": "msg-1", "content": " /a b50" });
    assert!(!gate.ack_now(&event), "消息事件不是交互, 不该回执");
    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    assert!(transport.acks().is_empty(), "消息 id 不能被当成交互 id 回执");
}

#[tokio::test]
async fn interaction_without_platform_id_falls_back_to_event_id() {
    let transport = AckTransport::new();
    let gate = ack(Arc::clone(&transport));
    let mut event = click("int-9");
    event.data = json!({ "type": 11, "id": "" });
    assert!(gate.ack_now(&event), "没有交互 id 时回退到事件 id");
    assert_eq!(wait_for(&transport, 1).await, vec![String::from("ev-int")]);
}

#[tokio::test]
async fn every_click_is_acked_exactly_once() {
    let transport = AckTransport::new();
    let gate = ack(Arc::clone(&transport));
    for id in ["int-1", "int-2", "int-3"] {
        assert!(gate.ack_now(&click(id)));
    }
    let seen = wait_for(&transport, 3).await;
    assert_eq!(
        seen,
        vec![String::from("int-1"), String::from("int-2"), String::from("int-3")]
    );
}
