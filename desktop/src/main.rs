use felrax_ui::{FelraxUi, create_click_handler};
use galileo::control::UserEventHandler;

fn main() {
    let (map, drawing_mode, draw_color, draw_size, current_layer, drawing_in_progress) =
        FelraxUi::create_initial_map_with_layers();

    let handler = create_click_handler(
        drawing_mode.clone(),
        draw_color.clone(),
        draw_size.clone(),
        current_layer.clone(),
        drawing_in_progress.clone(),
    );

    galileo_egui::InitBuilder::new(map)
        .with_handlers([Box::new(handler) as Box<dyn UserEventHandler>])
        .with_app_builder(move |map_state, cc| {
            Box::new(FelraxUi::new_with_layers(
                map_state,
                cc,
                drawing_mode.clone(),
                draw_color.clone(),
                draw_size.clone(),
                current_layer.clone(),
            ))
        })
        .init()
        .expect("Couldn't create desktop window");
}
