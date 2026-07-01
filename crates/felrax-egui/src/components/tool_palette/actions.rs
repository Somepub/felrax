use felrax_core::{
    map::handler::{drawing::DrawMode, milgraphic::GraphicMode},
    milgraphics::GraphicSidc,
};

impl super::ToolPalette {
    pub(crate) fn select_dot(&self) {
        self.cancel_drawing();
        self.cancel_graphic();
        self.marker_meta.write().select_dot();
    }

    pub(crate) fn select_text(&self) {
        self.cancel_drawing();
        self.cancel_graphic();
        self.marker_meta.write().select_text();
    }

    pub(crate) fn select_mil_symbol(&self) {
        self.cancel_drawing();
        self.cancel_graphic();
        self.marker_meta.write().select_mil_symbol();
    }

    pub(crate) fn start_drawing(&self, mode: DrawMode) {
        self.marker_meta.write().cancel();
        self.cancel_graphic();
        self.drawing.write().start(mode);
    }

    pub(crate) fn start_graphic(&self, graphic: GraphicSidc) {
        self.marker_meta.write().cancel();
        self.cancel_drawing();

        let mut meta = self.graphic_meta.write();

        meta.reset();
        meta.state.graphic = graphic;
        meta.mode = GraphicMode::Placing;
    }

    pub(crate) fn cancel_drawing(&self) {
        self.drawing.write().cancel();
    }

    pub(crate) fn cancel_graphic(&self) {
        let mut meta = self.graphic_meta.write();

        meta.mode = GraphicMode::None;
        meta.reset();
    }

    pub(crate) fn dismiss(&self) {
        let mut menu = self.menu_state.write();

        menu.show_draw_selection = false;
        menu.show_marker_selection = false;
    }

    pub(crate) fn close_all(&self) {
        self.dismiss();
        self.cancel_drawing();
        self.marker_meta.write().cancel();
        self.cancel_graphic();
    }
}
