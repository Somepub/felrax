use super::super::ComponentIcons;
use super::{PanelShell, Rect, ResponsivePanel, Ui, UiTheme, pos2, vec2};
use eframe::egui::{Context, RawInput, ViewportId};

fn input(viewport: Rect, density: f32) -> RawInput {
    let mut input = RawInput {
        screen_rect: Some(viewport),
        ..Default::default()
    };
    input
        .viewports
        .get_mut(&ViewportId::ROOT)
        .unwrap()
        .native_pixels_per_point = Some(density);
    input
}

#[test]
fn scroll_content_reaches_the_panel_edge() {
    for density in [1.0, 2.75, 3.0] {
        for footer_height in [0.0, 56.0] {
            let ctx = Context::default();
            ComponentIcons::install_fonts(&ctx);
            let viewport = Rect::from_min_size(pos2(0.0, 0.0), vec2(360.0, 720.0));
            let mut content_clip = Rect::NOTHING;

            for _ in 0..3 {
                let mut output = ctx.run_ui(input(viewport, density), |ui| {
                    let shell = PanelShell::new("scroll_panel").footer_height(footer_height);
                    let body = |ui: &mut Ui, _: UiTheme| {
                        content_clip = ui.clip_rect();
                        for row in 0..100 {
                            ui.label(format!("Row {row}"));
                        }
                    };
                    if footer_height > 0.0 {
                        shell.show_with_footer(ui, body, |ui, _| {
                            ui.label("Footer");
                        });
                    } else {
                        shell.show(ui, body);
                    }
                });
                output.textures_delta.clear();
            }

            assert!(
                (content_clip.bottom() - (viewport.bottom() - footer_height)).abs() < 0.5,
                "density={density}, footer={footer_height}, content_clip={content_clip:?}"
            );
        }
    }
}

#[test]
fn fixed_body_reaches_the_panel_edge() {
    let ctx = Context::default();
    ComponentIcons::install_fonts(&ctx);
    let viewport = Rect::from_min_size(pos2(0.0, 0.0), vec2(320.0, 640.0));
    let mut content = Rect::NOTHING;

    for _ in 0..3 {
        let mut output = ctx.run_ui(input(viewport, 1.0), |ui| {
            PanelShell::new("fixed_panel")
                .body_scroll(false)
                .show(ui, |ui, _| content = ui.max_rect());
        });
        output.textures_delta.clear();
    }

    assert!(
        (content.bottom() - viewport.bottom()).abs() < 0.5,
        "{content:?}"
    );
}

#[test]
fn panel_keeps_its_bottom_edge_during_viewport_resizes() {
    let ctx = Context::default();

    for size in [
        vec2(360.0, 720.0),
        vec2(360.0, 320.0),
        vec2(360.0, 720.0),
        vec2(320.0, 480.0),
        vec2(320.0, 250.0),
        vec2(320.0, 480.0),
    ] {
        let viewport = Rect::from_min_size(pos2(0.0, 0.0), size);
        let mut panel = Rect::NOTHING;
        let mut output = ctx.run_ui(input(viewport, 2.75), |ui| {
            ResponsivePanel::new("resizing_panel").show(ui, |_, geometry| panel = geometry.rect);
        });
        output.textures_delta.clear();

        assert!(
            (panel.bottom() - viewport.bottom()).abs() < 0.5,
            "viewport={viewport:?}, panel={panel:?}"
        );
    }
}
