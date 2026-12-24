//! Video settings panel for Codex application panels.
use super::{CodexPanel, Panel, Ui, UiIcon, UiTheme, bullet, callout, codex_link, heading, step};

impl CodexPanel {
    pub(super) fn show_video(&self, ui: &mut Ui, theme: UiTheme) {
        callout(
            ui,
            theme,
            "CAMERA FEED",
            "Stream sends live camera video. Watch lists incoming streams. A still photo is added from Add to Map > Image.",
        );
        heading(ui, theme, "Start a stream");
        step(
            ui,
            theme,
            1,
            "Open Camera Feed > Stream",
            "Choose Public or Local, then select one or more enabled secure channels under Send to channels.",
        );
        step(
            ui,
            theme,
            2,
            "Choose a camera and quality",
            "Set FPS, resolution, bitrate, and quality. Lower FPS, resolution, and bitrate when the network is constrained.",
        );
        step(
            ui,
            theme,
            3,
            "Start Streaming",
            "The button stays disabled until at least one eligible channel is selected. Stop Streaming when the session ends.",
        );
        heading(ui, theme, "Choose the route");
        bullet(
            ui,
            theme,
            "Public uses Iroh transport for viewers reached through the public network path.",
        );
        bullet(
            ui,
            theme,
            "Local uses RTP over UDP multicast. The sender and viewers need a LAN/VPN that passes multicast traffic. Check with your network administrator if the stream will not open.",
        );
        heading(ui, theme, "Watch a stream");
        step(
            ui,
            theme,
            1,
            "Open Camera Feed > Watch",
            "Find the sender and check whether the stream is marked Public or Local.",
        );
        step(
            ui,
            theme,
            2,
            "Open the stream",
            "Public streams start in the viewer. Press Watch for a Local multicast stream. If you see an error, choose Retry.",
        );
        bullet(
            ui,
            theme,
            "If video is missing, confirm the sender is still streaming, your device is on the same channel, the selected route is reachable, and your network allows the transport.",
        );
        #[cfg(target_os = "android")]
        bullet(
            ui,
            theme,
            "Allow camera access when prompted, then choose Front or Back.",
        );
        #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
        bullet(
            ui,
            theme,
            "Choose a listed camera. If it is unavailable, allow Felrax to use the camera in system settings.",
        );
        #[cfg(not(target_arch = "wasm32"))]
        codex_link(
            ui,
            theme,
            "Open Camera Feed",
            UiIcon::Camera,
            Panel::Camera,
            &self.menu_state,
        );
        #[cfg(target_arch = "wasm32")]
        callout(
            ui,
            theme,
            "BROWSER NOTE",
            "The native camera panel is not available in this build. Use a desktop or Android build for camera streaming.",
        );
    }
}
