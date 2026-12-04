use std::sync::Arc;

use aurorix_gateway::ProtocolEvent;
use aurorix_log::Logger;

use crate::event::INTERACTION_CREATE;
use crate::interaction::interaction_id;
use crate::ports::ReplyTransport;

pub const MODULE: &str = "ack";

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
