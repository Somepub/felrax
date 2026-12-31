use crate::felrax_message::{Circle, Drawing, Feature, MilGraphic, Point, drawing, feature::Geom};
use crate::map::renderer::{FeatureSource, MapRenderer, RenderEvent, RenderReceiver as _};
use crate::map::{MapObjectInfo, MapStateHandle, state::MapState, web_mercator_to_lat_lon};
use crate::milgraphics::{GraphicKind, GraphicSidc};
use galileo::{Map, MapBuilder, Messenger, render::WgpuRenderer};
use galileo_types::cartesian::{CartesianPoint2d as _, Point2, Size};
use parking_lot::RwLock;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

struct Redraw(Arc<AtomicBool>);

impl Messenger for Redraw {
    fn request_redraw(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

const WIDTH: u32 = 1240;
const HEIGHT: u32 = 2772;
const RESOLUTION: f64 = 100.0;

fn point(x: f64, y: f64) -> Point {
    let (lat, lon) = web_mercator_to_lat_lon(Point2::new(x, y));
    Point { lat, lon }
}

fn scene(count: usize, kind: &str, center: Point2, spread: f64) -> Vec<Feature> {
    let graphics: Vec<_> = GraphicSidc::all()
        .iter()
        .filter(|graphic| graphic.kind() != GraphicKind::Point)
        .filter(|graphic| graphic.sample_points().len() > 1)
        .collect();
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
    let mut random = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1_u64 << 53) as f64
    };
    (0..count)
        .map(|index| {
            let x = center.x() + (random() - 0.5) * f64::from(WIDTH) * RESOLUTION * spread;
            let y = center.y() + (random() - 0.5) * f64::from(HEIGHT) * RESOLUTION * spread;
            let size = (100.0 + 150.0 * random()) * RESOLUTION;
            let plain = match kind {
                "mil" => false,
                "plain" => true,
                _ => index % 4 == 3,
            };
            let geom = if plain && index % 8 == 7 {
                Geom::Circle(Circle {
                    radius_m: size * 0.5,
                })
            } else if plain {
                Geom::Drawing(Drawing {
                    kind: drawing::Kind::Freehand as i32,
                    points: (0..40)
                        .map(|step| {
                            let t = f64::from(step) / 39.0;
                            point(x + size * t, y + size * 0.2 * (t * 12.0).sin())
                        })
                        .collect(),
                    ..Default::default()
                })
            } else {
                let graphic = graphics[index % graphics.len()];
                let sample = graphic.sample_points();
                let (mut low, mut high) = ((f64::MAX, f64::MAX), (f64::MIN, f64::MIN));
                for cp in &sample {
                    low = (low.0.min(cp.x), low.1.min(cp.y));
                    high = (high.0.max(cp.x), high.1.max(cp.y));
                }
                let scale = size / (high.0 - low.0).max(high.1 - low.1).max(1e-9);
                Geom::Milgraphic(MilGraphic {
                    route: None,
                    drawing_resolution: RESOLUTION,
                    width: 0.0,
                    sidc: graphic.sidc().to_owned(),
                    control_points: sample
                        .iter()
                        .map(|cp| point(x + (cp.x - low.0) * scale, y - (cp.y - low.1) * scale))
                        .collect(),
                })
            };
            Feature {
                uid: format!("drawing-{index}"),
                pos: Some(point(x, y)),
                geom: Some(geom),
                ..Default::default()
            }
        })
        .collect()
}

struct Bench {
    gpu: WgpuRenderer,
    map: Map,
    state: MapStateHandle,
    renderer: MapRenderer,
    redraw: Arc<AtomicBool>,
}

#[derive(Default)]
struct Samples(Vec<f64>);

impl Samples {
    fn line(&mut self) -> String {
        self.0.sort_by(f64::total_cmp);
        let at = |share: f64| self.0[((self.0.len() - 1) as f64 * share) as usize];
        let mean = self.0.iter().sum::<f64>() / self.0.len() as f64;
        format!(
            "mean {mean:7.2}  p50 {:7.2}  p95 {:7.2}  max {:7.2}",
            at(0.5),
            at(0.95),
            at(1.0)
        )
    }
}

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

impl Bench {
    fn event(&mut self, event: RenderEvent) {
        self.renderer
            .render(&mut self.map, &self.state, event)
            .unwrap();
    }

    fn runtime_pass(&mut self) -> f64 {
        let start = Instant::now();
        while self.renderer.has_pending_display_scale_refresh()
            && start.elapsed() < Duration::from_millis(4)
        {
            self.renderer
                .render_display_scale_refresh_step(&mut self.map, &self.state, 1)
                .unwrap();
        }
        ms(start)
    }

    fn frame(&mut self) -> f64 {
        self.redraw.store(false, Ordering::Relaxed);
        let start = Instant::now();
        self.gpu.render(&self.map).unwrap();
        ms(start)
    }

    fn finish(&self) {
        pollster(self.gpu.get_image()).unwrap();
    }

    fn settle(&mut self) -> (usize, f64) {
        let start = Instant::now();
        let mut frames = 0;
        loop {
            self.runtime_pass();
            self.frame();
            frames += 1;
            let waiting = self.renderer.has_pending_display_scale_refresh()
                || self.redraw.load(Ordering::Relaxed);
            if !waiting || frames > 20_000 {
                return (frames, ms(start));
            }
        }
    }

    fn add(&mut self, feature: Feature) {
        self.state
            .read()
            .object_info
            .write()
            .upsert(MapObjectInfo::feature(
                feature.clone(),
                1,
                "sender".into(),
                vec![],
                false,
                0,
            ));
        self.event(RenderEvent::AddFeature {
            feature,
            source: FeatureSource::Local,
        });
    }

    fn pan(&mut self, dx: f64) {
        let view = self.map.view().clone();
        let moved = view.translate_by_pixels(Point2::new(0.0, 0.0), Point2::new(dx, 0.0));
        self.map.set_view(moved);
    }
}

fn pollster<T>(future: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}

fn setting<T: std::str::FromStr>(name: &str, fallback: T) -> T {
    std::env::var(name)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(fallback)
}

#[test]
#[ignore = "measures speed; run in release mode with --ignored --nocapture"]
fn many_drawings() {
    crate::text::init_fonts();
    let kinds: String = setting("PERF_KIND", "mixed".to_owned());
    let counts: String = setting("PERF_COUNTS", "100,300,1000".to_owned());
    for kind in kinds.split(',') {
        for count in counts.split(',') {
            run(
                kind,
                setting("PERF_SPREAD", 1.0),
                count.parse().unwrap(),
                setting("PERF_DPI", 1.5),
            );
        }
    }
}

fn run(kind: &str, spread: f64, count: usize, dpi: f32) {
    let gpu = pollster(WgpuRenderer::new_with_texture_rt(Size::new(WIDTH, HEIGHT))).unwrap();
    let redraw = Arc::new(AtomicBool::new(false));
    let center = Point2::new(2_750_000.0, 8_100_000.0);
    let mut map = MapBuilder::default()
        .with_projected_position(center)
        .with_resolution(RESOLUTION)
        .with_messenger(Redraw(redraw.clone()))
        .build();
    map.set_size(Size::new(
        f64::from(WIDTH) / f64::from(dpi),
        f64::from(HEIGHT) / f64::from(dpi),
    ));
    map.set_view(map.view().clone().with_dpi_scale_factor(dpi));
    let mut bench = Bench {
        gpu,
        map,
        state: Arc::new(RwLock::new(MapState::default())),
        renderer: MapRenderer::new(),
        redraw,
    };
    bench
        .renderer
        .set_messenger(Arc::new(Redraw(bench.redraw.clone())));
    bench.event(RenderEvent::InitLayers);
    let features = scene(count + 1, kind, center, spread);
    let (extra, features) = features.split_last().unwrap();

    println!("== {kind} drawings={count} spread={spread} dpi={dpi}");
    let start = Instant::now();
    for feature in features {
        bench.add(feature.clone());
    }
    println!("load build            {:8.1} ms", ms(start));
    let (frames, total) = bench.settle();
    bench.finish();
    println!("load draw             {total:8.1} ms in {frames} frames");
    let stats = bench.gpu.stats();
    println!(
        "gpu buffers           {:8.2} MB in {} bundles, {} textures",
        stats.packed_buffer_bytes as f64 / 1e6,
        stats.packed_bundles,
        stats.texture_entries
    );

    let mut cpu = Samples::default();
    let start = Instant::now();
    const PAN: usize = 60;
    for index in 0..PAN {
        bench.pan(if index % 20 < 10 { 6.0 } else { -6.0 });
        cpu.0.push(bench.frame());
    }
    bench.finish();
    let whole = ms(start) / PAN as f64;
    println!("pan cpu/frame         {}", cpu.line());
    println!("pan cpu+gpu/frame     {whole:8.2} ms");

    for (name, octaves) in [("zoom in", -1.0_f64), ("zoom out", 1.0)] {
        let mut frame = Samples::default();
        let mut passes = Samples::default();
        let mut drawn = bench.map.view().resolution();
        let first = drawn;
        const ZOOM: usize = 40;
        let start = Instant::now();
        for index in 1..=ZOOM {
            let resolution = first * (octaves * index as f64 / ZOOM as f64).exp2();
            let view = bench.map.view().clone().with_resolution(resolution);
            bench.map.set_view(view);
            let mut pass = 0.0;
            if (resolution / drawn).log2().abs() >= 0.125 - 1e-9 {
                drawn = resolution;
                let begin = Instant::now();
                bench.event(RenderEvent::RefreshDisplayScale);
                pass += ms(begin);
            }
            pass += bench.runtime_pass();
            passes.0.push(pass);
            frame.0.push(bench.frame());
        }
        bench.finish();
        let whole = ms(start) / ZOOM as f64;
        println!("{name:<9}cpu/frame    {}", frame.line());
        println!("{name:<9}update/frame {}", passes.line());
        println!("{name:<9}all/frame    {whole:8.2} ms");
        let (frames, total) = bench.settle();
        println!("{name:<9}settles in   {total:8.1} ms, {frames} frames");
    }

    let start = Instant::now();
    bench.add(extra.clone());
    let build = ms(start);
    let (frames, total) = bench.settle();
    println!("add one               {build:.1} ms build, {total:.1} ms in {frames} frames");

    let mut frame = Samples::default();
    let mut moved = features[count / 2].clone();
    let start = Instant::now();
    const EDIT: usize = 30;
    for _ in 0..EDIT {
        shift(&mut moved, 0.002);
        bench.add(moved.clone());
        bench.runtime_pass();
        frame.0.push(bench.frame());
    }
    bench.finish();
    println!("edit one cpu/frame    {}", frame.line());
    println!("edit one all/frame    {:8.2} ms", ms(start) / EDIT as f64);
    let (frames, total) = bench.settle();
    println!("edit one settles in   {total:8.1} ms, {frames} frames");
}

fn shift(feature: &mut Feature, longitude: f64) {
    if let Some(pos) = &mut feature.pos {
        pos.lon += longitude;
    }
    match &mut feature.geom {
        Some(Geom::Milgraphic(graphic)) => {
            for point in &mut graphic.control_points {
                point.lon += longitude;
            }
        }
        Some(Geom::Drawing(drawing)) => {
            for point in &mut drawing.points {
                point.lon += longitude;
            }
        }
        _ => {}
    }
}
