use eframe::egui::Context;

use crate::components::camera::CameraFeedPanel;

pub fn poll_and_schedule(ctx: &Context, camera_feed: &mut CameraFeedPanel) {
    let camera_changed = poll_camera(ctx, camera_feed);

    if camera_changed {
        ctx.request_repaint();
    }
}

pub fn poll_camera(ctx: &Context, camera_feed: &mut CameraFeedPanel) -> bool {
    let preview_active = camera_feed.poll_preview(ctx);

    let stream_active = camera_feed.receive.poll_frames(ctx)
        || preview_active
        || !camera_feed.receive.streams_empty();

    camera_feed.receive.tick_removals();

    stream_active
}
