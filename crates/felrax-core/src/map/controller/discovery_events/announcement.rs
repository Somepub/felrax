//! Device announcements.

use super::{ControllerResult, MapController, MapError, discovery};
use crate::felrax_discovery::DeviceAnnouncement;

impl MapController {
    pub(super) fn receive_announcement(
        &mut self,
        announcement: DeviceAnnouncement,
    ) -> Result<ControllerResult, MapError> {
        if discovery::device_from_announcement(announcement).is_none() {
            return Ok(ControllerResult::unchanged());
        }
        Ok(ControllerResult {
            map_changed: false,
            ui_changed: true,
        })
    }
}
