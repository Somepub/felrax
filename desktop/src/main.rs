use atak_ui::FelraxUi;

fn main() {
    //env_logger::init();

    let map = FelraxUi::create_initial_map();

    galileo_egui::InitBuilder::new(map)
        .with_app_builder(|egui_map_state, _cc| Box::new(FelraxUi::new(egui_map_state, _cc)))
        .init()
        .expect("Couldn't create desktop window");
}
