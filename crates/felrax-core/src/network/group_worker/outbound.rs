use super::types::OutboundGroupMessage;
use crate::group::GroupProtocol;

pub(super) fn partition(
    messages: Vec<OutboundGroupMessage>,
) -> (Vec<OutboundGroupMessage>, Vec<OutboundGroupMessage>) {
    messages
        .into_iter()
        .partition(|message| message.protocol == GroupProtocol::Mls)
}
