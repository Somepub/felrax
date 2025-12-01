use egui::Context;
use winit::event::WindowEvent;

pub struct MapUiState {
    egui_ctx: Context,
    egui_state: egui_winit::State,
    egui_renderer: Option<egui_wgpu::Renderer>,
    sidebar_visible: bool,
}

impl MapUiState {
    pub fn new(window: &winit::window::Window) -> Self {
        let egui_ctx = Context::default();

        let mut style = (*egui_ctx.style()).clone();
        style.visuals = egui::Visuals::dark();
        egui_ctx.set_style(style);

        let egui_state = egui_winit::State::new(
            egui_ctx.clone(),
            egui::ViewportId::ROOT,
            window,
            None,
            None,
            None,
        );

        Self {
            egui_ctx,
            egui_state,
            egui_renderer: None,
            sidebar_visible: false,
        }
    }

    pub fn init_renderer(&mut self, device: &wgpu::Device, surface_format: wgpu::TextureFormat) {
        self.egui_renderer = Some(egui_wgpu::Renderer::new(
            device,
            surface_format,
            None,
            1,
            false,
        ));
        log::info!("egui renderer initialized with format {:?}", surface_format);
    }

    pub fn handle_event(&mut self, window: &winit::window::Window, event: &WindowEvent) -> bool {
        let response = self.egui_state.on_window_event(window, event);
        response.consumed
    }

    pub fn render(
        &mut self,
        window: &winit::window::Window,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        view: &wgpu::TextureView,
        screen_descriptor: egui_wgpu::ScreenDescriptor,
    ) {
        let Some(renderer) = &mut self.egui_renderer else {
            log::warn!("Attempted to render UI before renderer initialization");
            return;
        };

        let raw_input = self.egui_state.take_egui_input(window);

        let full_output = self.egui_ctx.run(raw_input, |ctx| {
            egui::TopBottomPanel::top("top_bar")
                .frame(
                    egui::Frame::none().fill(egui::Color32::from_rgba_unmultiplied(255, 0, 0, 200)),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        if ui.button("☰").clicked() {
                            self.sidebar_visible = !self.sidebar_visible;
                        }
                        ui.label("Felrax Map Viewer");
                    });
                });

            if self.sidebar_visible {
                egui::SidePanel::left("sidebar")
                    .default_width(250.0)
                    .frame(
                        egui::Frame::none()
                            .fill(egui::Color32::from_rgba_unmultiplied(255, 0, 0, 230)),
                    )
                    .show(ctx, |ui| {
                        ui.heading("Menu");
                        ui.separator();

                        ui.label("Map Controls");
                        ui.label("• Drag to pan");
                        ui.label("• Scroll to zoom");
                        ui.label("• Right-click to rotate");

                        ui.separator();

                        ui.label("Felrax Map Viewer");
                        ui.label("Powered by Maplibre & egui");

                        ui.separator();

                        if ui.button("Close Sidebar").clicked() {
                            self.sidebar_visible = false;
                        }
                    });
            }
        });

        self.egui_state
            .handle_platform_output(window, full_output.platform_output);

        let clipped_primitives = self
            .egui_ctx
            .tessellate(full_output.shapes, full_output.pixels_per_point);

        for (id, image_delta) in &full_output.textures_delta.set {
            renderer.update_texture(device, queue, *id, image_delta);
        }

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("egui_encoder"),
        });

        renderer.update_buffers(
            device,
            queue,
            &mut encoder,
            &clipped_primitives,
            &screen_descriptor,
        );

        {
            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("egui_render_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });

            // SAFETY: egui-wgpu 0.29 requires RenderPass<'static> but the render pass
            // is actually valid for the duration of this scope. This is a known limitation
            // of the egui-wgpu API that was fixed in later versions.
            let render_pass_static: &mut wgpu::RenderPass<'static> =
                unsafe { std::mem::transmute(&mut render_pass) };

            renderer.render(render_pass_static, &clipped_primitives, &screen_descriptor);
        }

        for id in &full_output.textures_delta.free {
            renderer.free_texture(id);
        }

        queue.submit(std::iter::once(encoder.finish()));
    }
}
