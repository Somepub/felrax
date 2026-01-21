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
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};

const STEPS: usize = 256;

pub struct ArrowPointSymbol {
    size_px: f32,
    heading_idx: Arc<AtomicU16>,
    outline_enabled: Arc<AtomicBool>,

    // precomputed, owned paints (NO borrows)
    halo_on: Arc<Vec<PointPaint<'static>>>,
    main_on: Arc<Vec<PointPaint<'static>>>,
    halo_off: Arc<Vec<PointPaint<'static>>>,
    main_off: Arc<Vec<PointPaint<'static>>>,
}

impl ArrowPointSymbol {
    pub fn new(
        size_px: f32,
        heading_idx: Arc<AtomicU16>,
        outline_enabled: Arc<AtomicBool>,
    ) -> Self {
        let contours = precompute_contours(STEPS);

        let mut halo_on = Vec::with_capacity(STEPS);
        let mut main_on = Vec::with_capacity(STEPS);
        let mut halo_off = Vec::with_capacity(STEPS);
        let mut main_off = Vec::with_capacity(STEPS);

        for contour in contours {
            let contour = Box::leak(Box::new(contour));

            let halo = PointPaint::shape(Color::rgba(0, 0, 0, 0), contour, size_px)
                .with_outline(Color::WHITE, (size_px * 0.5).clamp(0.6, 2.0));

            let main = PointPaint::shape(Color::rgba(0, 170, 255, 235), contour, size_px)
                .with_outline(Color::BLACK, 0.25);

            let halo_plain = PointPaint::shape(Color::rgba(0, 0, 0, 0), contour, size_px);

            let main_plain = PointPaint::shape(Color::rgba(0, 170, 255, 235), contour, size_px);

            halo_on.push(halo);
            main_on.push(main);
            halo_off.push(halo_plain);
            main_off.push(main_plain);
        }

        Self {
            size_px,
            heading_idx,
            outline_enabled,
            halo_on: Arc::new(halo_on),
            main_on: Arc::new(main_on),
            halo_off: Arc::new(halo_off),
            main_off: Arc::new(main_off),
        }
    }

    // When marker zoomed in it looks weird
    // Quick hack fix is to disable outline when zoomed in but its still weird
    // TODO:: Quick maths and fix it
}

impl<F> Symbol<F> for ArrowPointSymbol {
    fn render(
        &self,
        _feature: &F,
        geometry: &Geom<Point3>,
        min_resolution: f64,
        bundle: &mut RenderBundle,
    ) {
        info!(
            "Rendering arrow point symbol is_outlined: {}",
            self.outline_enabled.load(Ordering::Relaxed)
        );

        let idx = (self.heading_idx.load(Ordering::Relaxed) as usize) % self.main_on.len();

        let outlined = self.outline_enabled.load(Ordering::Relaxed);

        let (halo, main) = if outlined {
            (&self.halo_on[idx], &self.main_on[idx])
        } else {
            (&self.halo_off[idx], &self.main_off[idx])
        };

        // let dot = PointPaint::circle(Color::BLACK, self.size_px * 0.12);

        match geometry {
            Geom::Point(p) => {
                if outlined {
                    bundle.add_point(p, halo, min_resolution);
                }
                bundle.add_point(p, main, min_resolution);
                // bundle.add_point(p, &dot, min_resolution);
            }
            Geom::MultiPoint(points) => {
                for p in points.iter_points() {
                    if outlined {
                        bundle.add_point(&p, halo, min_resolution);
                    }
                    bundle.add_point(&p, main, min_resolution);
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
