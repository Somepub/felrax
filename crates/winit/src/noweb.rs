use std::{marker::PhantomData, path::PathBuf};

use maplibre::{
    environment::OffscreenKernelConfig,
    event_loop::EventLoop,
    io::apc::SchedulerAsyncProcedureCall,
    kernel::{Kernel, KernelBuilder},
    map::Map,
    platform::{
        http_client::ReqwestHttpClient, run_multithreaded, scheduler::TokioScheduler,
        ReqwestOffscreenKernelEnvironment,
    },
    render::{builder::RendererBuilder, resource::Head, settings::WgpuSettings, RenderPlugin},
    style::Style,
    window::{HeadedMapWindow, MapWindow, MapWindowConfig, PhysicalSize, WindowCreateError},
};
use winit::{event::WindowEvent, window::WindowAttributes};

use super::WinitMapWindow;
use crate::{WinitEnvironment, WinitEventLoop};

#[derive(Clone)]
pub struct WinitMapWindowConfig<ET> {
    title: String,
    #[cfg(target_os = "android")]
    android_app: crate::android_activity::AndroidApp,

    phantom_et: PhantomData<ET>,
}

#[cfg(target_os = "android")]
impl<ET> WinitMapWindowConfig<ET> {
    pub fn new(title: String, android_app: winit::platform::android::activity::AndroidApp) -> Self {
        Self {
            title,
            android_app,
            phantom_et: Default::default(),
        }
    }
}

#[cfg(not(target_os = "android"))]
impl<ET> WinitMapWindowConfig<ET> {
    pub fn new(title: String) -> Self {
        Self {
            title,
            phantom_et: Default::default(),
        }
    }
}

impl<ET: 'static + Clone> MapWindowConfig for WinitMapWindowConfig<ET> {
    type MapWindow = WinitMapWindow<ET>;

    fn create(&self) -> Result<Self::MapWindow, WindowCreateError> {
        let mut raw_event_loop_builder = winit::event_loop::EventLoop::<ET>::with_user_event();

        #[cfg(target_os = "android")]
        use winit::platform::android::EventLoopBuilderExtAndroid;
        #[cfg(target_os = "android")]
        let mut raw_event_loop_builder =
            raw_event_loop_builder.with_android_app(self.android_app.clone());

        let raw_event_loop = raw_event_loop_builder
            .build()
            .map_err(|_| WindowCreateError::EventLoop)?;

        let window = raw_event_loop
            .create_window(WindowAttributes::new().with_title(&self.title))
            .map_err(|_| WindowCreateError::Window)?;

        Ok(Self::MapWindow {
            window,
            event_loop: Some(WinitEventLoop {
                event_loop: raw_event_loop,
            }),
        })
    }
}

impl<ET> MapWindow for WinitMapWindow<ET> {
    fn size(&self) -> PhysicalSize {
        let size = self.window.inner_size();
        #[cfg(target_os = "android")]
        let window_size = PhysicalSize::new(size.width, size.height)
            .unwrap_or(PhysicalSize::new(100, 100).unwrap());

        #[cfg(not(target_os = "android"))]
        let window_size =
            PhysicalSize::new(size.width, size.height).expect("failed to get window dimensions.");
        window_size
    }
}

/// Custom event loop runner that integrates UI overlay
pub fn run_headed_map_with_ui<P>(
    cache_path: Option<P>,
    window_config: WinitMapWindowConfig<()>,
    wgpu_settings: WgpuSettings,
) where
    P: Into<PathBuf>,
{
    run_multithreaded(async {
        type Environment<S, HC, APC> =
            WinitEnvironment<S, HC, ReqwestOffscreenKernelEnvironment, APC, ()>;

        let cache_path = cache_path.map(|path| path.into());
        let client = ReqwestHttpClient::new(cache_path.clone());

        let kernel: Kernel<Environment<_, _, _>> = KernelBuilder::new()
            .with_map_window_config(window_config)
            .with_http_client(client.clone())
            .with_apc(SchedulerAsyncProcedureCall::new(
                TokioScheduler::new(),
                OffscreenKernelConfig {
                    cache_directory: cache_path.map(|path| path.to_str().unwrap().to_string()),
                },
            ))
            .with_scheduler(TokioScheduler::new())
            .build();

        let renderer_builder = RendererBuilder::new().with_wgpu_settings(wgpu_settings);

        let mut map = Map::new(
            Style::default(),
            kernel,
            renderer_builder,
            vec![
                Box::new(RenderPlugin::default()),
                Box::new(maplibre::vector::VectorPlugin::<
                    maplibre::vector::DefaultVectorTransferables,
                >::default()),
                #[cfg(debug_assertions)]
                Box::new(maplibre::debug::DebugPlugin::default()),
            ],
        )
        .unwrap();

        #[cfg(not(target_os = "android"))]
        {
            map.initialize_renderer().await.unwrap();
        }

        let window = &map.window().window;
        log::info!("Initializing Felrax UI overlay...");
        let mut ui_state = felrax_ui::MapUiState::new(window);
        let mut ui_initialized = false;

        let event_loop = map
            .window_mut()
            .take_event_loop()
            .expect("event loop is not available");

        let raw_event_loop = event_loop.event_loop;

        use crate::input::{InputController, UpdateState};
        use instant::Instant;
        use winit::event::{ElementState, Event, KeyEvent};
        use winit::event_loop::ActiveEventLoop;
        use winit::keyboard::{Key, NamedKey};

        let mut last_render_time = Instant::now();
        let mut input_controller = InputController::new(0.2, 100.0, 0.1);
        let mut scale_factor = map.window().scale_factor();

        raw_event_loop
            .run(move |event, window_target: &ActiveEventLoop| {
                match event {
                    Event::DeviceEvent { ref event, .. } => {
                        input_controller.device_input(event);
                    }
                    Event::WindowEvent {
                        ref event,
                        window_id,
                    } if window_id == map.window().id().into() => {
                        let window = &map.window().window;
                        let ui_consumed = ui_state.handle_event(window, event);

                        if !ui_consumed {
                            let map_ptr: *mut Map<Environment<_, _, _>> = &mut map;

                            input_controller
                                .query_handler_mut()
                                .set_on_click(move |x, y| unsafe {
                                    (*map_ptr).on_user_click(x, y);
                                });

                            match event {
                                WindowEvent::RedrawRequested => {
                                    if !map.is_initialized() {
                                        return;
                                    }

                                    if !ui_initialized {
                                        if let Ok(ctx) = map.context() {
                                            let surface_format =
                                                ctx.renderer.resources.surface.surface_format();
                                            ui_state.init_renderer(
                                                &*ctx.renderer.device,
                                                surface_format,
                                            );
                                            ui_initialized = true;
                                            log::info!("UI renderer initialized");
                                        }
                                    }

                                    let now = Instant::now();
                                    let dt = now - last_render_time;
                                    last_render_time = now;

                                    if let Ok(map_context) = map.context_mut() {
                                        input_controller.update_state(map_context, dt);
                                    }

                                    // Render map first
                                    map.run_schedule().expect("Failed to run schedule!");

                                    // Now render UI on top - this gets a NEW surface texture
                                    if ui_initialized {
                                        let window_ptr =
                                            &map.window().window as *const winit::window::Window;

                                        if let Ok(ctx) = map.context_mut() {
                                            let device = &*ctx.renderer.device;
                                            let queue = &ctx.renderer.queue;
                                            let surface = &ctx.renderer.resources.surface;

                                            if let Head::Headed(window_head) = surface.head() {
                                                if let Ok(output) =
                                                    window_head.surface().get_current_texture()
                                                {
                                                    let view = output.texture.create_view(
                                                        &wgpu::TextureViewDescriptor {
                                                            label: None,
                                                            format: None,
                                                            dimension: None,
                                                            aspect: wgpu::TextureAspect::All,
                                                            base_mip_level: 0,
                                                            mip_level_count: None,
                                                            base_array_layer: 0,
                                                            array_layer_count: None,
                                                        },
                                                    );

                                                    let screen_descriptor =
                                                        egui_wgpu::ScreenDescriptor {
                                                            size_in_pixels: [
                                                                surface.size().width(),
                                                                surface.size().height(),
                                                            ],
                                                            pixels_per_point: scale_factor as f32,
                                                        };

                                                    unsafe {
                                                        ui_state.render(
                                                            &*window_ptr,
                                                            device,
                                                            queue,
                                                            &view,
                                                            screen_descriptor,
                                                        );
                                                    }

                                                    output.present();
                                                }
                                            }
                                        }
                                    }

                                    map.window().request_redraw();
                                }
                                _ => {}
                            }

                            if !input_controller.window_input(event, scale_factor) {
                                match event {
                                    WindowEvent::CloseRequested
                                    | WindowEvent::KeyboardInput {
                                        event:
                                            KeyEvent {
                                                state: ElementState::Pressed,
                                                logical_key: Key::Named(NamedKey::Escape),
                                                ..
                                            },
                                        ..
                                    } => window_target.exit(),
                                    WindowEvent::Resized(winit::dpi::PhysicalSize {
                                        width,
                                        height,
                                    }) => {
                                        if let Some(size) = PhysicalSize::new(*width, *height) {
                                            if let Ok(map_context) = map.context_mut() {
                                                map_context.resize(size, scale_factor);
                                                map.window().request_redraw();
                                            }
                                        }
                                    }
                                    WindowEvent::ScaleFactorChanged {
                                        scale_factor: new_scale_factor,
                                        ..
                                    } => {
                                        if let Ok(map_context) = map.context_mut() {
                                            log::info!("New scaling factor: {}", new_scale_factor);
                                            scale_factor = *new_scale_factor;
                                            map_context.resize(
                                                map_context.renderer.resources.surface.size(),
                                                scale_factor,
                                            );
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                    Event::Suspended => {
                        log::info!("Suspending and dropping render state.");
                        map.reset()
                    }
                    _ => {}
                }
            })
            .expect("event loop creation failed")
    })
}

pub fn run_headed_map<P>(
    cache_path: Option<P>,
    window_config: WinitMapWindowConfig<()>,
    wgpu_settings: WgpuSettings,
) where
    P: Into<PathBuf>,
{
    run_multithreaded(async {
        type Environment<S, HC, APC> =
            WinitEnvironment<S, HC, ReqwestOffscreenKernelEnvironment, APC, ()>;

        let cache_path = cache_path.map(|path| path.into());
        log::info!("Cache path: {:?}", cache_path);

        let client = ReqwestHttpClient::new(cache_path.clone());

        log::info!("Building kernel...");
        let kernel: Kernel<Environment<_, _, _>> = KernelBuilder::new()
            .with_map_window_config(window_config)
            .with_http_client(client.clone())
            .with_apc(SchedulerAsyncProcedureCall::new(
                TokioScheduler::new(),
                OffscreenKernelConfig {
                    cache_directory: cache_path.map(|path| path.to_str().unwrap().to_string()),
                },
            ))
            .with_scheduler(TokioScheduler::new())
            .build();

        log::info!("Building renderer...");
        let renderer_builder = RendererBuilder::new().with_wgpu_settings(wgpu_settings);

        log::info!("Creating map with Style::default()...");
        let style = Style::default();
        log::info!("Style zoom: {:?}", style.zoom);
        log::info!("Style center: {:?}", style.center);
        log::info!("Style sources: {:?}", style.sources.len());
        log::info!("Style layers: {:?}", style.layers.len());

        let mut map = Map::new(
            style,
            kernel,
            renderer_builder,
            vec![
                Box::new(RenderPlugin::default()),
                Box::new(maplibre::vector::VectorPlugin::<
                    maplibre::vector::DefaultVectorTransferables,
                >::default()),
                #[cfg(debug_assertions)]
                Box::new(maplibre::debug::DebugPlugin::default()),
            ],
        )
        .unwrap();

        log::info!("Map created successfully!");

        #[cfg(not(target_os = "android"))]
        {
            log::info!("Initializing renderer...");
            map.initialize_renderer().await.unwrap();
            log::info!("Renderer initialized successfully!");
        }

        log::info!("Window size: {:?}", map.window().size());
        log::info!("Is map initialized: {}", map.is_initialized());

        log::info!("Taking event loop...");
        let event_loop = map
            .window_mut()
            .take_event_loop()
            .expect("event loop is not available");

        log::info!("Starting event loop...");
        event_loop
            .run(map, None)
            .expect("event loop creation failed")
    })
}
