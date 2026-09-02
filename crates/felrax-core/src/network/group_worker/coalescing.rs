use super::types::OutboundGroupMessage;
use crate::group::GroupId;
use std::collections::HashMap;

const MAX_TRANSIENTS_PER_GROUP: usize = 256;

pub(super) fn coalesce_outbound(messages: Vec<OutboundGroupMessage>) -> Vec<OutboundGroupMessage> {
    let mut result = Vec::<Option<OutboundGroupMessage>>::with_capacity(messages.len());
    let mut positions = HashMap::<(Vec<u8>, Vec<u8>), usize>::new();
    let mut group_counts = HashMap::<GroupId, usize>::new();
    for message in messages {
        if let Some(key) = message.policy.coalesce_key.clone() {
            if let Some(position) = positions.insert(key, result.len())
                && let Some(replaced) = result.get_mut(position)
            {
                if replaced.is_some() {
                    *replaced = None;
                    if let Some(count) = group_counts.get_mut(&message.group_id) {
                        *count = count.saturating_sub(1);
                    }
                }
            }
            let count = group_counts.entry(message.group_id).or_default();
            if *count >= MAX_TRANSIENTS_PER_GROUP {
                if let Some((position, _)) = result.iter().enumerate().find(|(_, item)| {
                    item.as_ref().is_some_and(|item| {
                        item.group_id == message.group_id && item.policy.coalesce_key.is_some()
                    })
                }) {
                    result[position] = None;
                    *count = count.saturating_sub(1);
                }
            }
            *count += 1;
        }
        result.push(Some(message));
    }
    result.into_iter().flatten().collect()
}
