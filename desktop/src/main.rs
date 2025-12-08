use atak_ui::AtakApp;

fn main() {
    // Optional but recommended: enables logging from galileo/wgpu/etc.
    env_logger::init();

    // Create the initial map via your UI crate.
    let map = AtakApp::create_initial_map();

    // InitBuilder owns the eframe / wgpu / egui setup for desktop runs.
    // This is essentially the official quick-start pattern. :contentReference[oaicite:3]{index=3}
    galileo_egui::InitBuilder::new(map)
        .with_title("ATAK-like Rust app")
        // Let your app own EguiMapState:
        .with_app_builder(|egui_map_state, _cc| {
            // _cc is eframe::CreationContext if you ever want it.
            Box::new(AtakApp::new(egui_map_state))
        })
        .init()
        .expect("Couldn't create desktop window");
}
