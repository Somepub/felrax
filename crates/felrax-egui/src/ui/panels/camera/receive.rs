//! Receive handling for camera application panels.

use felrax_core::felrax_message::StreamAnnounce;
use felrax_core::group::GroupId;
use felrax_core::profile::Identity;

use crate::ui::components::tokens::*;
#[cfg(target_os = "android")]
pub use decode::decode_loop_software;
use eframe::egui::{
    Align, Area, Color32, ColorImage, Context, Frame, Layout, Order, RichText, TextureHandle,
    TextureOptions, Ui,
};
pub use felrax_core::camera::RgbaFrame;
#[cfg(target_os = "android")]
pub use felrax_core::camera::decode;
use felrax_core::camera::iroh::IrohStream;
use felrax_core::camera::rtp::{RtpStream, SrtpCredentials};
use felrax_core::camera::viewer::StreamViewer;
use felrax_core::felrax_message::CameraSignalType;
use felrax_core::map::{CameraUiEvent, MapStateHandle};
use felrax_core::ui_profile;
use std::collections::{HashMap, HashSet};
use web_time::Instant;

const MAX_WATCHED_STREAMS: usize = 8;

use crate::ui::components::{
    ButtonContent, ButtonSize, ButtonVariant, ComponentButtons, ComponentMedia, TextureFit, UiIcon,
    UiTheme,
};

#[derive(Clone)]
pub struct StreamInfo {
    pub stream_uid: String,
    pub is_rtp: bool,
    pub multicast_group: String,
    pub rtp_port: i32,
    pub callsign: String,
}

struct StreamTile {
    viewer: StreamViewer,
    texture: Option<TextureHandle>,
    frame_count: u64,
    start: Instant,
    last_frame_time: Instant,
    last_fps_time: Instant,
    last_fps_count: u64,
    display_fps: f64,
}

pub struct StreamPanel {
    pub streams: HashMap<String, StreamInfo>,
    tiles: HashMap<String, StreamTile>,
    callsigns: HashMap<String, String>,
    pending_removal: HashMap<String, Instant>,
    stream_groups: HashMap<String, HashSet<GroupId>>,
    active_tickets: HashMap<String, Vec<u8>>,
    rtp_credentials: HashMap<(String, GroupId), SrtpCredentials>,
    pub fullscreen_uid: Option<String>,
}

impl StreamPanel {
    pub fn new() -> Self {
        Self {
            streams: HashMap::new(),
            tiles: HashMap::new(),
            callsigns: HashMap::new(),
            pending_removal: HashMap::new(),
            stream_groups: HashMap::new(),
            active_tickets: HashMap::new(),
            rtp_credentials: HashMap::new(),
            fullscreen_uid: None,
        }
    }

    pub fn open_iroh(&mut self, ticket_bytes: Vec<u8>, sender_uid: &str, identity: Identity) {
        if !self.tiles.contains_key(sender_uid) && self.tiles.len() >= MAX_WATCHED_STREAMS {
            log::warn!("Camera viewer limit reached; not opening Iroh stream {sender_uid}");
            return;
        }
        let transport = Box::new(IrohStream::new(
            ticket_bytes,
            sender_uid.to_owned(),
            identity,
        ));
        let viewer = StreamViewer::start(transport, sender_uid);

        self.tiles.insert(
            sender_uid.to_owned(),
            StreamTile {
                viewer,
                texture: None,
                frame_count: 0,
                start: Instant::now(),
                last_frame_time: Instant::now(),
                last_fps_time: Instant::now(),
                last_fps_count: 0,
                display_fps: 0.0,
            },
        );
    }

    pub fn poll_frames(&mut self, ctx: &Context) -> bool {
        let mut changed = false;

        for (uid, tile) in &mut self.tiles {
            let mut last = None;
            let mut drained = 0;

            while let Ok(frame) = tile.viewer.frame_rx.try_recv() {
                last = Some(frame);
                drained += 1;
            }

            if let Some(frame) = last {
                tile.frame_count += drained;
                tile.last_frame_time = Instant::now();

                let elapsed = tile.last_fps_time.elapsed().as_secs_f64();

                if elapsed >= 2.0 && tile.frame_count > tile.last_fps_count {
                    tile.display_fps = (tile.frame_count - tile.last_fps_count) as f64 / elapsed;

                    tile.last_fps_time = Instant::now();
                    tile.last_fps_count = tile.frame_count;
                }

                let image =
                    ColorImage::from_rgba_unmultiplied([frame.width, frame.height], &frame.rgba);
                if let Some(texture) = tile.texture.as_mut() {
                    texture.set(image, TextureOptions::LINEAR);
                } else {
                    tile.texture = Some(ctx.load_texture(
                        format!("stream_{uid}"),
                        image,
                        TextureOptions::LINEAR,
                    ));
                }

                changed = true;
            }
        }

        changed
    }

    pub fn streams_empty(&self) -> bool {
        self.streams.is_empty()
    }

    pub fn has_active_viewers(&self) -> bool {
        !self.tiles.is_empty()
    }

    pub fn upsert_stream(&mut self, group_id: GroupId, stream: &StreamAnnounce) {
        if stream.active {
            self.stream_groups
                .entry(stream.stream_uid.clone())
                .or_default()
                .insert(group_id);
            self.upsert_active_stream(group_id, stream);
        } else {
            self.rtp_credentials
                .remove(&(stream.stream_uid.clone(), group_id));
            if let Some(groups) = self.stream_groups.get_mut(&stream.stream_uid) {
                groups.remove(&group_id);
                if groups.is_empty() {
                    self.stream_groups.remove(&stream.stream_uid);
                    self.pending_removal
                        .entry(stream.stream_uid.clone())
                        .or_insert_with(Instant::now);
                }
            } else {
                self.pending_removal
                    .entry(stream.stream_uid.clone())
                    .or_insert_with(Instant::now);
            }
        }
    }

    pub fn on_iroh_offer(
        &mut self,
        ticket_bytes: Vec<u8>,
        from_uid: &str,
        callsign: &str,
        identity: Identity,
    ) {
        self.pending_removal.remove(from_uid);

        if self.active_tickets.get(from_uid) == Some(&ticket_bytes) {
            return;
        }
        if !self.tiles.contains_key(from_uid) && self.tiles.len() >= MAX_WATCHED_STREAMS {
            log::warn!("Camera viewer limit reached; ignoring Iroh offer from={from_uid}");
            return;
        }

        log::info!("IROH offer from={from_uid}");

        if let Some(existing) = self.tiles.remove(from_uid) {
            existing.viewer.stop();
            log::info!("IROH stopping old stream from {from_uid}");
        }

        self.callsigns
            .insert(from_uid.to_owned(), callsign.to_owned());
        self.active_tickets
            .insert(from_uid.to_owned(), ticket_bytes.clone());

        self.streams
            .entry(from_uid.to_owned())
            .or_insert(StreamInfo {
                stream_uid: from_uid.to_owned(),
                is_rtp: false,
                multicast_group: String::new(),
                rtp_port: 0,
                callsign: callsign.to_owned(),
            });

        self.open_iroh(ticket_bytes, from_uid, identity);
    }

    fn on_srtp_offer(
        &mut self,
        group_id: GroupId,
        from_uid: &str,
        payload: &str,
    ) -> Result<(), String> {
        use base64::Engine as _;

        let encoded = payload
            .strip_prefix("SRTP1:")
            .ok_or_else(|| "missing SRTP offer version".to_owned())?;
        let mut material = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .map_err(|error| format!("invalid SRTP offer encoding: {error}"))?;
        if material.len() != 36 {
            material.fill(0);
            return Err("invalid SRTP AES-128-GCM key material length".to_owned());
        }
        let mut key = [0; 16];
        let mut salt = [0; 12];
        key.copy_from_slice(&material[..16]);
        salt.copy_from_slice(&material[16..28]);
        let ssrc = u32::from_be_bytes(material[28..32].try_into().unwrap());
        let rollover_counter = u32::from_be_bytes(material[32..36].try_into().unwrap());
        material.fill(0);
        let credentials = SrtpCredentials::new(key, salt, ssrc, rollover_counter);
        let credential_key = (from_uid.to_owned(), group_id);
        if self
            .rtp_credentials
            .get(&credential_key)
            .is_some_and(|current| {
                current.same_media_key(&credentials)
                    && current.rollover_counter() > credentials.rollover_counter()
            })
        {
            return Ok(());
        }
        self.rtp_credentials
            .insert(credential_key, credentials.clone());

        if let Some(stream) = self.streams.get(from_uid).cloned()
            && stream.is_rtp
            && self
                .stream_groups
                .get(from_uid)
                .is_some_and(|groups| groups.contains(&group_id))
        {
            self.open_rtp(stream, credentials);
        }
        Ok(())
    }

    fn open_rtp(&mut self, stream: StreamInfo, credentials: SrtpCredentials) {
        let Ok(port) = u16::try_from(stream.rtp_port) else {
            log::warn!("Ignoring RTP stream with invalid port {}", stream.rtp_port);
            return;
        };
        if port < 1024 {
            log::warn!("Ignoring RTP stream with invalid port {port}");
            return;
        }
        let ssrc = credentials.ssrc().to_be_bytes();
        let rollover_counter = credentials.rollover_counter().to_be_bytes();
        let ticket = [
            credentials.key().as_slice(),
            credentials.salt().as_slice(),
            &ssrc,
            &rollover_counter,
        ]
        .concat();
        if self.active_tickets.get(&stream.stream_uid) == Some(&ticket) {
            return;
        }
        if let Some(current) = self.active_tickets.get(&stream.stream_uid)
            && current.len() == 36
            && current[..32] == ticket[..32]
            && self
                .tiles
                .get(&stream.stream_uid)
                .is_some_and(|tile| tile.frame_count > 0)
        {
            self.active_tickets
                .insert(stream.stream_uid.clone(), ticket);
            return;
        }
        if !self.tiles.contains_key(&stream.stream_uid) && self.tiles.len() >= MAX_WATCHED_STREAMS {
            log::warn!(
                "Camera viewer limit reached; not opening RTP stream {}",
                stream.stream_uid
            );
            return;
        }
        if let Some(existing) = self.tiles.remove(&stream.stream_uid) {
            existing.viewer.stop();
        }
        let transport = Box::new(RtpStream::new(&stream.multicast_group, port, credentials));
        let viewer = StreamViewer::start(transport, &stream.stream_uid);
        self.tiles.insert(
            stream.stream_uid.clone(),
            StreamTile {
                viewer,
                texture: None,
                frame_count: 0,
                start: Instant::now(),
                last_frame_time: Instant::now(),
                last_fps_time: Instant::now(),
                last_fps_count: 0,
                display_fps: 0.0,
            },
        );
        self.active_tickets.insert(stream.stream_uid, ticket);
    }

    pub fn poll_network_events(&mut self, map_state: &MapStateHandle, identity: Identity) {
        let events = map_state.write().take_camera_ui_events();
        for event in events {
            match event {
                CameraUiEvent::Stream { group_id, stream } => {
                    self.upsert_stream(group_id, &stream);
                }
                CameraUiEvent::IrohOffer { group_id, signal } => {
                    if CameraSignalType::try_from(signal.r#type).ok()
                        != Some(CameraSignalType::Offer)
                    {
                        continue;
                    }
                    use base64::Engine as _;
                    if signal.payload.starts_with("SRTP1:") {
                        if let Err(error) =
                            self.on_srtp_offer(group_id, &signal.from_uid, &signal.payload)
                        {
                            log::warn!(
                                "Ignoring invalid SRTP camera offer from={}: {error}",
                                signal.from_uid
                            );
                        }
                        continue;
                    }
                    match base64::engine::general_purpose::STANDARD.decode(signal.payload) {
                        Ok(ticket) => {
                            self.on_iroh_offer(
                                ticket,
                                &signal.from_uid,
                                &signal.from_uid,
                                identity.clone(),
                            );
                        }
                        Err(error) => log::warn!(
                            "Ignoring invalid camera stream offer from={}: {error}",
                            signal.from_uid
                        ),
                    }
                }
            }
        }
    }

    pub fn tick_removals(&mut self) {
        let now = Instant::now();

        self.pending_removal.retain(|uid, since| {
            if now.duration_since(*since).as_secs() < 1 {
                return true;
            }

            if let Some(tile) = self.tiles.get(uid) {
                tile.viewer.stop();
            }

            self.streams.remove(uid);
            self.tiles.remove(uid);
            self.active_tickets.remove(uid);
            self.stream_groups.remove(uid);
            self.rtp_credentials
                .retain(|(stream_uid, _), _| stream_uid != uid);

            log::info!("Stream {uid} deactivated removed");

            false
        });
    }

    pub fn show(&mut self, ui: &mut Ui, own_uid: &str) {
        if self.show_fullscreen(ui) {
            return;
        }

        if self.streams.is_empty() {
            ui.label(
                RichText::new("No streams available.")
                    .small()
                    .color(Color32::GRAY),
            );

            return;
        }

        for stream in self.streams.values().cloned().collect::<Vec<_>>() {
            if stream.stream_uid == own_uid {
                continue;
            }

            self.show_stream_group(ui, &stream);
            ui.add_space(2.0);
        }
    }

    fn upsert_active_stream(&mut self, group_id: GroupId, stream: &StreamAnnounce) {
        self.pending_removal.remove(&stream.stream_uid);

        use felrax_core::felrax_message::StreamTransport;

        let is_rtp = stream.transport == StreamTransport::RtpUdp as i32;

        let callsign = self
            .callsigns
            .get(&stream.stream_uid)
            .cloned()
            .unwrap_or_else(|| stream.stream_uid.clone());

        self.streams.insert(
            stream.stream_uid.clone(),
            StreamInfo {
                stream_uid: stream.stream_uid.clone(),
                is_rtp,
                multicast_group: stream.multicast_group.clone(),
                rtp_port: stream.rtp_port,
                callsign: callsign.clone(),
            },
        );
        if is_rtp
            && let Some(credentials) = self
                .rtp_credentials
                .get(&(stream.stream_uid.clone(), group_id))
                .cloned()
            && let Some(info) = self.streams.get(&stream.stream_uid).cloned()
        {
            self.open_rtp(info, credentials);
        }
    }

    fn show_fullscreen(&mut self, ui: &mut Ui) -> bool {
        let Some(uid) = self.fullscreen_uid.clone() else {
            return false;
        };

        let screen = ui.ctx().content_rect();
        let theme = UiTheme::tactical_dark();

        Area::new(eframe::egui::Id::unique("fullscreen_stream"))
            .fixed_pos(screen.min)
            .order(Order::Foreground)
            .show(ui.ctx(), |ui| {
                Frame::dark_canvas(ui.style()).show(ui, |ui| {
                    ui.set_min_size(screen.size());

                    if ui_profile::compact_ui() {
                        ui.add_space(32.0);
                    }

                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ComponentButtons::action_button(
                                ui,
                                theme,
                                "Close",
                                eframe::egui::Id::unique("camera_fullscreen_close"),
                                ButtonVariant::Secondary,
                                ButtonContent::IconLeading(UiIcon::Close),
                                ButtonSize::Regular,
                                true,
                            ) {
                                self.fullscreen_uid = None;
                            }
                        });
                    });

                    self.show_fullscreen_texture(ui, &uid);
                });
            });

        true
    }

    fn show_fullscreen_texture(&self, ui: &mut Ui, uid: &str) {
        let Some(tile) = self.tiles.get(uid) else {
            return;
        };

        let Some(texture) = &tile.texture else {
            return;
        };

        ComponentMedia::texture(ui, texture, TextureFit::contain(ui.available_size()));
    }

    fn show_stream_group(&mut self, ui: &mut Ui, stream: &StreamInfo) {
        let theme = UiTheme::tactical_dark();
        let display_name = if stream.callsign != stream.stream_uid {
            format!("{} Stream", stream.callsign)
        } else {
            format!(
                "{} Stream",
                &stream.stream_uid[..stream.stream_uid.len().min(8)]
            )
        };

        ui.group(|ui| {
            ui.set_min_width(ui.available_width() - 16.0);

            ui.horizontal(|ui| {
                ui.label(RichText::new(&display_name).strong());

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ComponentButtons::action_button(
                        ui,
                        theme,
                        "Fullscreen",
                        eframe::egui::Id::unique(("camera_fullscreen", &stream.stream_uid)),
                        ButtonVariant::Secondary,
                        ButtonContent::Text,
                        ButtonSize::Compact,
                        true,
                    ) {
                        self.fullscreen_uid = Some(stream.stream_uid.clone());
                    }

                    let (label, color) = if stream.is_rtp {
                        ("LAN · SRTP", Color32::from_rgb(100, 190, 150))
                    } else {
                        ("Iroh", Color32::from_rgb(100, 150, 255))
                    };

                    ui.label(RichText::new(label).size(FMONO).color(color));
                });
            });

            if stream.is_rtp {
                self.show_rtp_stream(ui, stream);
            } else {
                self.show_iroh_stream(ui, stream);
            }
        });
    }

    fn show_rtp_stream(&mut self, ui: &mut Ui, stream: &StreamInfo) {
        if let Some(tile) = self.tiles.get(&stream.stream_uid) {
            show_tile_texture(ui, tile, "active");
        } else {
            ui.label(
                RichText::new("Waiting for encrypted stream key...")
                    .size(FMONO)
                    .color(Color32::GRAY),
            );
        }
    }

    fn show_iroh_stream(&mut self, ui: &mut Ui, stream: &StreamInfo) {
        if let Some(tile) = self.tiles.get(&stream.stream_uid) {
            show_tile_texture(ui, tile, "active");
        } else {
            ui.label(
                RichText::new("Waiting for connection...")
                    .size(FMONO)
                    .color(Color32::GRAY),
            );
        }
    }
}

fn show_tile_texture(ui: &mut Ui, tile: &StreamTile, active_label: &str) {
    let duration = tile.start.elapsed();
    let frozen = tile.last_frame_time.elapsed().as_secs() > 5;

    if let Some(texture) = &tile.texture {
        ComponentMedia::texture_width(ui, texture, ui.available_width());

        let state = if frozen { "FREEZED" } else { active_label };

        let color = if frozen {
            Color32::from_rgb(220, 80, 80)
        } else {
            Color32::GRAY
        };

        ui.label(
            RichText::new(format!(
                "{} fr ({:.0} fps) {state} {}",
                tile.frame_count,
                tile.display_fps,
                format_duration(duration.as_secs()),
            ))
            .size(FMONO)
            .color(color),
        );
    } else {
        ui.label(RichText::new("Waiting...").size(FMONO).color(Color32::GRAY));
    }
}

fn format_duration(secs: u64) -> String {
    let hours = secs / 3600;
    let minutes = (secs % 3600) / 60;
    let seconds = secs % 60;

    if hours > 0 {
        format!("{hours}h{minutes:02}m{seconds:02}s")
    } else if minutes > 0 {
        format!("{minutes}m{seconds:02}s")
    } else {
        format!("{seconds}s")
    }
}

impl Drop for StreamPanel {
    fn drop(&mut self) {
        for tile in self.tiles.values() {
            tile.viewer.stop();
        }
        self.tiles.clear();
    }
}
