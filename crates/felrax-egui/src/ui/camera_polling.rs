//! Map camera synchronization for the Felrax UI.

use eframe::egui::Context;
use web_time::{Duration, Instant};

use super::CameraFeedPanel;

pub(super) fn poll_and_schedule(ctx: &Context, camera_feed: &mut CameraFeedPanel) {
    let camera_changed = poll_camera(ctx, camera_feed);
    let video_active = camera_feed.should_schedule_video_repaint();
    let voice_active = camera_feed.should_schedule_voice_repaint();

    if camera_changed {
        ctx.request_repaint();
    }
    if video_active || voice_active {
        ctx.request_repaint_after(Duration::from_millis(33));
    } else if !camera_feed.receive.streams_empty() {
        ctx.request_repaint_after(Duration::from_secs(1));
    }
}

fn poll_camera(ctx: &Context, camera_feed: &mut CameraFeedPanel) -> bool {
    let started_at = Instant::now();
    let stage_started_at = Instant::now();
    let network_changed = camera_feed.poll_network_events();
    let network_ms = stage_started_at.elapsed().as_millis();
    if network_changed.is_none() {
        ctx.request_repaint_after(Duration::from_millis(50));
    }
    let stage_started_at = Instant::now();
    let preview_active = camera_feed.poll_preview(ctx);
    let preview_ms = stage_started_at.elapsed().as_millis();

    let stage_started_at = Instant::now();
    let stream_changed = camera_feed.poll_stream_frames(ctx);
    let stream_frames_ms = stage_started_at.elapsed().as_millis();

    let stage_started_at = Instant::now();
    let removed = camera_feed.receive.tick_removals();
    let removals_ms = stage_started_at.elapsed().as_millis();

    let total_ms = started_at.elapsed().as_millis();
    if total_ms >= 10 {
        log::warn!(
            "Felrax camera UI poll breakdown network_events_ms={} preview_ms={} stream_frames_ms={} removals_ms={} total_ms={}",
            network_ms,
            preview_ms,
            stream_frames_ms,
            removals_ms,
            total_ms
        );
    }

    network_changed.unwrap_or(false) || preview_active || stream_changed || removed
}
