use std::sync::Arc;

use aurorix_gateway::ProtocolEvent;
use aurorix_log::Logger;

use crate::event::INTERACTION_CREATE;
use crate::interaction::interaction_id;
use crate::ports::ReplyTransport;

pub const MODULE: &str = "ack";

/// 按钮交互的协议回执: 事件一落地就立刻回, 不等工作池, 也不等业务处理。
/// 回执迟到会让 QQ 客户端的按钮一直转圈, 所以它只依赖 transport, 不依赖 pipeline。
pub struct InteractionAck {
    transport: Arc<dyn ReplyTransport>,
    logger: Arc<Logger>,
}

impl InteractionAck {
    pub fn new(transport: Arc<dyn ReplyTransport>, logger: Arc<Logger>) -> Self {
        Self { transport, logger }
    }

    pub fn target(event: &ProtocolEvent) -> Option<String> {
        if event.event_type.as_deref() != Some(INTERACTION_CREATE) {
            return None;
        }
        let id = interaction_id(event);
        (!id.is_empty()).then_some(id)
    }

    /// 收到即回执: 派发一个独立的回执任务后立即返回, 调用方的事件队列是否拥塞与它无关。
    pub fn ack_now(&self, event: &ProtocolEvent) -> bool {
        let Some(id) = Self::target(event) else {
            return false;
        };
        let transport = Arc::clone(&self.transport);
        let logger = Arc::clone(&self.logger);
        tokio::spawn(async move {
            if let Err(error) = transport.ack_interaction(&id).await {
                logger.warn(
                    MODULE,
                    &format!("按钮交互回执失败 interaction={id} error={error}"),
                );
            }
        });
        true
    }
}
