use eframe::egui::Context;
use web_time::Duration;

use crate::ui::CameraFeedPanel;

pub fn poll_and_schedule(ctx: &Context, camera_feed: &mut CameraFeedPanel) {
    let video_active = camera_feed.should_schedule_video_repaint();
    let camera_changed = poll_camera(ctx, camera_feed);

    if camera_changed {
        ctx.request_repaint();
    }
    if video_active {
        ctx.request_repaint_after(Duration::from_millis(33));
    }
}

pub fn poll_camera(ctx: &Context, camera_feed: &mut CameraFeedPanel) -> bool {
    camera_feed.poll_network_events();
    let preview_active = camera_feed.poll_preview(ctx);

    let stream_active = camera_feed.receive.poll_frames(ctx)
        || preview_active
        || !camera_feed.receive.streams_empty();

    camera_feed.receive.tick_removals();

    stream_active
}
