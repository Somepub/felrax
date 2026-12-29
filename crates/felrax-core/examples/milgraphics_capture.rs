//! Export the production vector renderer for a projected-coordinate fixture.
use felrax_core::milgraphics::{BBox, Cp, GraphicSidc, MilGraphic, MilGraphicOptions};
use serde::Deserialize;
use std::{env, error::Error, fs};

#[derive(Deserialize)]
struct Fixture {
    sidc: String,
    points: Vec<[f64; 2]>,
    center: [f64; 2],
    resolution: f64,
    width: u32,
    height: u32,
    stroke_width: f64,
    font_size: f64,
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args().collect();
    if args.len() != 3 {
        return Err("usage: milgraphics_capture FIXTURE.json OUTPUT.svg".into());
    }
    let fixture: Fixture = serde_json::from_slice(&fs::read(&args[1])?)?;
    if !fixture.resolution.is_finite()
        || fixture.resolution <= 0.0
        || !fixture.stroke_width.is_finite()
        || fixture.stroke_width <= 0.0
        || !fixture.font_size.is_finite()
        || fixture.font_size <= 0.0
        || fixture.points.is_empty()
        || fixture.width == 0
        || fixture.height == 0
        || fixture.points.iter().flatten().any(|v| !v.is_finite())
        || fixture.center.iter().any(|v| !v.is_finite())
    {
        return Err("invalid viewport or coordinates".into());
    }
    if GraphicSidc::from_code(&fixture.sidc).is_none() {
        return Err("unknown graphic identifier".into());
    }
    // The map renderer uses north-up coordinates internally, then flips Y for display.
    let points = fixture.points.iter().map(|p| Cp::new(p[0], p[1])).collect();
    let options = MilGraphicOptions {
        // Empty overrides use the reference palette where the template supplies it.
        stroke: String::new(),
        fill: String::new(),
        stroke_width: fixture.stroke_width * fixture.resolution,
        font_size: fixture.font_size * fixture.resolution,
        ..Default::default()
    };
    let graphic =
        MilGraphic::with_options_at_resolution(&fixture.sidc, points, options, fixture.resolution);
    let mut vector = graphic.as_vector().ok_or("no vector output")?;
    if vector.paths.is_empty() && vector.labels.is_empty() {
        return Err("empty vector output".into());
    }
    let transform = |p: &mut (f64, f64)| {
        p.0 = (p.0 - fixture.center[0]) / fixture.resolution + f64::from(fixture.width) / 2.0;
        p.1 = (fixture.center[1] - p.1) / fixture.resolution + f64::from(fixture.height) / 2.0;
    };
    for path in &mut vector.paths {
        for contour in &mut path.contours {
            for point in &mut contour.points {
                transform(point);
            }
        }
    }
    for label in &mut vector.labels {
        transform(&mut label.position);
    }
    let bounds = BBox::new(
        0.0,
        0.0,
        f64::from(fixture.width),
        f64::from(fixture.height),
    );
    fs::write(
        &args[2],
        vector.to_svg_with_style(bounds, fixture.stroke_width, fixture.font_size),
    )?;
    Ok(())
}
