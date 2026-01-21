use galileo::Color;
use galileo::layer::feature_layer::symbol::Symbol;
use galileo::render::point_paint::PointPaint;
use galileo::render::render_bundle::RenderBundle;

use galileo_types::MultiPoint as _;
use galileo_types::cartesian::Point2 as P2f;
use galileo_types::cartesian::Point3;
use galileo_types::geometry::Geom;
use galileo_types::impls::ClosedContour;
use log::info;

use std::sync::Arc;
use std::sync::atomic::{AtomicU16, Ordering};

const STEPS: usize = 256;

#[derive(Clone)]
pub struct ArrowPointSymbol {
    size_px: f32,
    outline: Option<(Color, f32)>,
    heading_idx: Arc<AtomicU16>,
    contours: Arc<Vec<ClosedContour<P2f<f32>>>>,
}

impl ArrowPointSymbol {
    pub fn new(size_px: f32, heading_idx: Arc<AtomicU16>) -> Self {
        let contours = Arc::new(precompute_contours(STEPS));
        Self {
            size_px,
            outline: None,
            heading_idx,
            contours,
        }
    }

    pub fn with_outline(mut self, color: Color, width_px: f32) -> Self {
        self.outline = Some((color, width_px));
        self
    }
}

impl<F> Symbol<F> for ArrowPointSymbol {
    fn render(
        &self,
        _feature: &F,
        geometry: &Geom<Point3>,
        min_resolution: f64,
        bundle: &mut RenderBundle,
    ) {
        info!("Rendering arrow point symbol");
        let idx = (self.heading_idx.load(Ordering::Relaxed) as usize) % self.contours.len();
        let contour = &self.contours[idx];
        let border_w = 0.25;
        let halo_w = 0.5;

        let halo = PointPaint::shape(Color::rgba(0, 0, 0, 0), contour, self.size_px * 1.12)
            .with_outline(Color::WHITE, halo_w);

        let main = PointPaint::shape(Color::rgba(0, 170, 255, 235), contour, self.size_px)
            .with_outline(Color::BLACK, border_w);

        // let dot = PointPaint::circle(Color::BLACK, self.size_px * 0.12);

        match geometry {
            Geom::Point(p) => {
                bundle.add_point(p, &halo, min_resolution);
                bundle.add_point(p, &main, min_resolution);
                // bundle.add_point(p, &dot, min_resolution);
            }
            Geom::MultiPoint(points) => {
                for p in points.iter_points() {
                    bundle.add_point(&p, &halo, min_resolution);
                    bundle.add_point(&p, &main, min_resolution);
                    // bundle.add_point(&p, &dot, min_resolution);
                }
            }
            _ => {}
        }
    }
}

fn precompute_contours(steps: usize) -> Vec<ClosedContour<P2f<f32>>> {
    // arrow shape
    let base: [(f32, f32); 4] = [
        (0.0, -1.55),  // tip
        (1.05, 1.35),  // right bottom corner
        (0.0, 1.05),   // notch (V cut)
        (-1.05, 1.35), // left bottom corner
    ];

    (0..steps)
        .map(|i| {
            let a = (i as f32) * (std::f32::consts::TAU / steps as f32);
            let (s, c) = a.sin_cos();

            let pts = base
                .iter()
                .map(|(x, y)| {
                    let rx = x * c - y * s;
                    let ry = x * s + y * c;
                    P2f::new(rx, ry)
                })
                .collect::<Vec<_>>();

            ClosedContour::new(pts)
        })
        .collect()
}

pub fn heading_rad_to_idx(heading_rad: f64) -> u16 {
    let two_pi = std::f64::consts::TAU;
    let h = heading_rad.rem_euclid(two_pi);
    let idx = (h / two_pi * STEPS as f64).round() as i64;
    (idx.rem_euclid(STEPS as i64)) as u16
}
