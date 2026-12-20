//! Arrow point handling for renderer symbols.

use crate::map::MapSymbolSize;
use galileo::Color;
use galileo::layer::feature_layer::symbol::Symbol;
use galileo::render::render_bundle::RenderBundle;
use galileo_types::cartesian::{CartesianPoint2d as _, Point2 as P2f};
use galileo_types::cartesian::{Point3, Vector2};
use galileo_types::geometry::Geom;
use galileo_types::impls::ClosedContour;
use galileo_types::{ClosedContour as _, MultiPoint as _};
use std::sync::Arc;
use std::sync::atomic::{AtomicU16, AtomicU32, Ordering};

const STEPS: usize = 256;

#[inline]
fn rgba8(c: Color) -> [u8; 4] {
    [c.r(), c.g(), c.b(), c.a()]
}

pub struct ArrowPointSymbol {
    size_px: Arc<AtomicU32>,
    heading_idx: Arc<AtomicU16>,
    shapes: Arc<Vec<&'static [(f32, f32)]>>,
}

impl ArrowPointSymbol {
    pub fn new(size_px: Arc<AtomicU32>, heading_idx: Arc<AtomicU16>) -> Self {
        let contours = precompute_contours(STEPS);

        let mut shapes: Vec<&'static [(f32, f32)]> = Vec::with_capacity(STEPS);

        for contour in contours {
            let pts: &'static [(f32, f32)] = Box::leak(
                contour
                    .iter_points()
                    .map(|p| (p.x(), p.y()))
                    .collect::<Vec<_>>()
                    .into_boxed_slice(),
            );

            shapes.push(pts);
        }

        Self {
            size_px,
            heading_idx,
            shapes: Arc::new(shapes),
        }
    }
}

impl<F> Symbol<F> for ArrowPointSymbol {
    fn render(
        &self,
        _feature: &F,
        geometry: &Geom<Point3>,
        _min_resolution: f64,
        bundle: &mut RenderBundle,
    ) {
        let idx = (self.heading_idx.load(Ordering::Relaxed) as usize) % self.shapes.len();
        let shape = self.shapes[idx];
        let size_px = f32::from_bits(self.size_px.load(Ordering::Relaxed));

        let halo_outline = Some((
            (size_px * MapSymbolSize::SelfMarkerHaloScale.points()).clamp(
                MapSymbolSize::SelfMarkerHaloMin.points(),
                MapSymbolSize::SelfMarkerHaloMax.points(),
            ),
            rgba8(Color::WHITE),
        ));
        let main_outline = Some((
            MapSymbolSize::SelfMarkerOutline.points(),
            rgba8(Color::BLACK),
        ));

        let fill = rgba8(Color::rgba(0, 170, 255, 235));

        match geometry {
            Geom::Point(p) => {
                if let Some((w, c)) = halo_outline {
                    bundle.add_screen_shape(
                        p,
                        shape,
                        size_px,
                        rgba8(Color::rgba(0, 0, 0, 0)),
                        Some((w, c)),
                        Vector2::new(0.0, 0.0),
                        false,
                    );
                }

                bundle.add_screen_shape(
                    p,
                    shape,
                    size_px,
                    fill,
                    main_outline,
                    Vector2::new(0.0, 0.0),
                    false,
                );
            }
            Geom::MultiPoint(points) => {
                for p in points.iter_points() {
                    if let Some((w, c)) = halo_outline {
                        bundle.add_screen_shape(
                            &p,
                            shape,
                            size_px,
                            rgba8(Color::rgba(0, 0, 0, 0)),
                            Some((w, c)),
                            Vector2::new(0.0, 0.0),
                            false,
                        );
                    }

                    bundle.add_screen_shape(
                        &p,
                        shape,
                        size_px,
                        fill,
                        main_outline,
                        Vector2::new(0.0, 0.0),
                        false,
                    );
                }
            }
            _ => {}
        }
    }
}

fn screen_contour(index: usize, steps: usize) -> [(f32, f32); 4] {
    let (sin, cos) = (index as f32 * (std::f32::consts::TAU / steps as f32)).sin_cos();
    [(0.0, -1.55), (1.05, 1.35), (0.0, 1.05), (-1.05, 1.35)]
        .map(|(x, y)| (x * cos - y * sin, x * sin + y * cos))
}

pub(crate) fn screen_arrow(index: u16) -> [(f32, f32); 4] {
    screen_contour(index as usize, STEPS)
}

fn precompute_contours(steps: usize) -> Vec<ClosedContour<P2f<f32>>> {
    (0..steps)
        .map(|i| {
            // Only the GPU contour uses an upward-positive Y axis.
            ClosedContour::new(
                screen_contour(i, steps)
                    .map(|(x, y)| P2f::new(x, -y))
                    .to_vec(),
            )
        })
        .collect()
}

pub fn heading_rad_to_idx(heading_rad: f64) -> u16 {
    let two_pi = std::f64::consts::TAU;
    let h = heading_rad.rem_euclid(two_pi);
    let idx = (h / two_pi * STEPS as f64).round() as i64;
    (idx.rem_euclid(STEPS as i64)) as u16
}

#[cfg(test)]
mod tests {
    use super::{STEPS, heading_rad_to_idx, precompute_contours};
    use galileo_types::cartesian::CartesianPoint2d as _;
    use galileo_types::contour::ClosedContour as _;
    #[test]
    fn compass_headings_draw_arrow_tip_in_correct_shader_direction() {
        let contours = precompute_contours(STEPS);
        for (degrees, expected_x, expected_y) in [
            (0.0_f64, 0.0, 1.55),
            (90.0, 1.55, 0.0),
            (180.0, 0.0, -1.55),
            (270.0, -1.55, 0.0),
        ] {
            let index = heading_rad_to_idx(degrees.to_radians()) as usize;
            let (x, y) = super::screen_arrow(index as u16)[0];
            assert!((x - expected_x).abs() < 0.001 && (y + expected_y).abs() < 0.001);
            let tip = contours[index].iter_points().next().unwrap();
            assert!((tip.x() - expected_x).abs() < 0.001, "heading={degrees}");
            assert!((tip.y() - expected_y).abs() < 0.001, "heading={degrees}");
        }
    }
}
