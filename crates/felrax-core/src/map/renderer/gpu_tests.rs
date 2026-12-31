use crate::felrax_message::{Feature, MilGraphic, Point, feature::Geom};
use crate::map::renderer::layers::test_gpu;
use crate::map::renderer::{FeatureSource, MapRenderer, RenderEvent, RenderReceiver as _};
use crate::map::state::MapState;
use crate::map::{MapStateHandle, web_mercator_to_lat_lon};
use crate::milgraphics::{BBox, GraphicKind, GraphicSidc};
use galileo::{Color, MapBuilder, render::WgpuRenderer};
use galileo_types::cartesian::{CartesianPoint2d as _, Point2, Size};
use parking_lot::RwLock;
use std::{
    collections::{BTreeSet, HashSet},
    sync::Arc,
};

const SIZE: u32 = 300;

async fn dark_pixels(
    gpu: &mut WgpuRenderer,
    sidc: &str,
    corners: [(f64, f64); 2],
    view: (Point2, f64),
) -> Vec<(i32, i32)> {
    dark_pixels_at_scale(gpu, sidc, corners, view, 1.0).await
}

async fn dark_pixels_at_scale(
    gpu: &mut WgpuRenderer,
    sidc: &str,
    corners: [(f64, f64); 2],
    (center, resolution): (Point2, f64),
    dpi: f32,
) -> Vec<(i32, i32)> {
    let mut map = MapBuilder::default()
        .with_projected_position(center)
        .with_resolution(resolution)
        .build();
    let side = f64::from(SIZE) / f64::from(dpi);
    map.set_size(Size::new(side, side));
    let state: MapStateHandle = Arc::new(RwLock::new(MapState::default()));
    let mut renderer = MapRenderer::new();
    renderer
        .render(&mut map, &state, RenderEvent::InitLayers)
        .unwrap();
    let points: Vec<_> = corners
        .iter()
        .map(|&(x, y)| {
            let (lat, lon) = web_mercator_to_lat_lon(Point2::new(
                center.x() + x * resolution,
                center.y() + y * resolution,
            ));
            Point { lat, lon }
        })
        .collect();
    let feature = Feature {
        uid: "graphic".to_owned(),
        pos: points.first().copied(),
        geom: Some(Geom::Milgraphic(MilGraphic {
            route: None,
            drawing_resolution: resolution,
            width: 0.0,
            sidc: sidc.to_owned(),
            control_points: points,
        })),
        ..Default::default()
    };
    state
        .read()
        .object_info
        .write()
        .upsert(crate::map::MapObjectInfo::feature(
            feature.clone(),
            1,
            "sender".into(),
            vec![],
            false,
            0,
        ));
    renderer
        .render(
            &mut map,
            &state,
            RenderEvent::AddFeature {
                feature,
                source: FeatureSource::Local,
            },
        )
        .unwrap();
    map.set_view(map.view().clone().with_dpi_scale_factor(dpi));
    renderer
        .render(&mut map, &state, RenderEvent::RefreshDisplayScale)
        .unwrap();
    while renderer.has_pending_display_scale_refresh() {
        renderer
            .render_display_scale_refresh_step(&mut map, &state, 8)
            .unwrap();
    }
    map.load_layers();
    gpu.render(&map).unwrap();
    let pixels = gpu.get_image().await.unwrap();
    pixels
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
        .filter(|(_, pixel)| pixel[..3].iter().all(|channel| *channel < 60))
        .map(|(index, _)| {
            let index = index as i32;
            let side = SIZE as i32;
            (index % side - side / 2, index / side - side / 2)
        })
        .collect()
}

#[tokio::test]
async fn labels_and_hatching_are_painted_where_they_belong() {
    crate::text::init_fonts();
    let Some((_turn, mut gpu)) = test_gpu(SIZE).await else {
        eprintln!("skipped: no GPU adapter");
        return;
    };
    gpu.set_background(Color::WHITE);

    let ellipse = dark_pixels(
        &mut gpu,
        "TG:DefendedAreaEllipse",
        [(0.0, 0.0), (80.0, 0.0)],
        (Point2::new(0.0, 0.0), 100.0),
    )
    .await;
    let below: Vec<_> = ellipse.iter().filter(|(_, y)| *y > 44).collect();
    let rows: BTreeSet<_> = below.iter().map(|(_, y)| *y).collect();
    let height = rows.last().unwrap() - rows.first().unwrap();
    assert!(
        (24..44).contains(&height),
        "two stacked lines, got {height}"
    );
    assert!(ellipse.iter().all(|(_, y)| *y > -44));

    let area = dark_pixels(
        &mut gpu,
        "TG:NoFireAreaCircular",
        [(0.0, 0.0), (80.0, 0.0)],
        (Point2::new(0.0, 0.0), 100.0),
    )
    .await;
    let dark: HashSet<_> = area.into_iter().collect();
    let stripes: Vec<_> = dark
        .iter()
        .filter(|(x, y)| (900..3_600).contains(&(x * x + y * y)))
        .collect();
    let stays_dark = |down: i32| {
        stripes
            .iter()
            .filter(|(x, y)| dark.contains(&(x + 5, y + 5 * down)))
            .count()
    };
    assert!(stripes.len() > 500);
    assert!(stays_dark(-1) * 10 > stripes.len() * 9);
    assert!(stays_dark(1) * 4 < stripes.len());
}

#[tokio::test]
async fn lines_and_labels_keep_their_size_on_high_resolution_screens() {
    crate::text::init_fonts();
    let Some((_turn, mut gpu)) = test_gpu(SIZE).await else {
        eprintln!("skipped: no GPU adapter");
        return;
    };
    gpu.set_background(Color::WHITE);
    let view = (Point2::new(0.0, 0.0), 100.0);

    for dpi in [1.0, 1.5, 2.0, 3.0] {
        let line = dark_pixels_at_scale(
            &mut gpu,
            "TG:CoordinatedFireLine",
            [(-200.0, 0.0), (200.0, 0.0)],
            view,
            dpi,
        )
        .await;
        let stroke: HashSet<_> = line.iter().filter(|(_, y)| y.abs() < 9).collect();
        let columns: BTreeSet<_> = stroke.iter().map(|(x, _)| *x).collect();
        let thickness = stroke.len() as f32 / columns.len() as f32 / dpi;
        assert!((1.3..=2.5).contains(&thickness), "{dpi}: line {thickness}");
        let runs = columns
            .iter()
            .filter(|x| !columns.contains(&(*x - 1)))
            .count();
        let dash = columns.len() as f32 / runs as f32 / dpi;
        assert!((9.0..=16.0).contains(&dash), "{dpi}: dash {dash}");

        let level = if dpi > 1.0 { 12.0 } else { 1.0 };
        for (name, end, least) in [
            ("level", (24.0, 0.0), level),
            ("slanted", (17.0, 17.0), 30.0),
        ] {
            let corners = [(-end.0, -end.1), end];
            let ink = dark_pixels_at_scale(&mut gpu, "TG:PhaseLine", corners, view, dpi).await;
            let letters: Vec<_> = ink
                .iter()
                .map(|(x, y)| (*x as f32 / dpi, *y as f32 / dpi))
                .filter(|(x, y)| x.hypot(*y) > 26.0)
                .collect();
            let reach = letters.iter().map(|(x, y)| x.hypot(*y)).fold(0.0, f32::max);
            let area = letters.len() as f32 / dpi / dpi;
            assert!((31.0..=38.0).contains(&reach), "{dpi} {name}: {reach}");
            assert!((least..=42.0).contains(&area), "{dpi} {name}: {area}");
        }
    }
}

#[tokio::test]
async fn marks_stay_connected_at_close_zoom_far_from_the_equator() {
    crate::text::init_fonts();
    let Some((_turn, mut gpu)) = test_gpu(SIZE).await else {
        eprintln!("skipped: no GPU adapter");
        return;
    };
    gpu.set_background(Color::WHITE);

    for (name, limit) in [("FortifiedLine", 0), ("ForwardLineOfOwnTroops", 3)] {
        for slope in [0.0, 3.0, 9.0] {
            let pixels = dark_pixels(
                &mut gpu,
                &format!("TG:{name}"),
                [(-100.0, -slope), (100.0, slope)],
                (Point2::new(2_782_987.3, 7_967_317.4), 0.3),
            )
            .await;
            let columns: BTreeSet<_> = pixels.iter().map(|(x, _)| *x).collect();
            let missing = (-95..95).filter(|x| !columns.contains(x)).count();
            assert!(missing <= limit, "{name} at slope {slope}: {missing}");
        }
    }
}

#[tokio::test]
async fn tactical_point_stays_legible_across_zoom_levels() {
    let Some((_turn, mut gpu)) = test_gpu(SIZE).await else {
        eprintln!("skipped: no GPU adapter");
        return;
    };
    gpu.set_background(Color::GRAY);
    let mut map = MapBuilder::default()
        .with_projected_position(Point2::new(0.0, 0.0))
        .with_resolution(1.0)
        .build();
    map.set_size(Size::new(f64::from(SIZE), f64::from(SIZE)));
    let state = Arc::new(RwLock::new(MapState::default()));
    let mut renderer = MapRenderer::new();
    renderer
        .render(&mut map, &state, RenderEvent::InitLayers)
        .unwrap();
    let feature = Feature {
        uid: "point".to_owned(),
        pos: Some(Point { lat: 0.0, lon: 0.0 }),
        geom: Some(Geom::Milsymbol(crate::felrax_message::MilSymbol {
            sidc: "140325000024060100000000000000".to_owned(),
            ..Default::default()
        })),
        ..Default::default()
    };
    state
        .read()
        .object_info
        .write()
        .upsert(crate::map::MapObjectInfo::feature(
            feature.clone(),
            1,
            "sender".into(),
            vec![],
            false,
            0,
        ));
    renderer
        .render(
            &mut map,
            &state,
            RenderEvent::AddFeature {
                feature,
                source: FeatureSource::Local,
            },
        )
        .unwrap();
    for resolution in [1.0, 25.0, 500.0] {
        map.set_view(map.view().with_resolution(resolution));
        map.load_layers();
        gpu.render(&map).unwrap();
        let pixels = gpu.get_image().await.unwrap();
        let row = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .skip((SIZE * SIZE / 2) as usize)
            .take(SIZE as usize);
        let ink = row.clone().filter(|p| p[0] < 100).count();
        let halo = row.filter(|p| p[0] > 220).count();
        assert!(
            (30..=36).contains(&ink),
            "resolution {resolution}, ink {ink}"
        );
        assert!(halo >= 2, "resolution {resolution}, halo {halo}");
    }
    let probe = Point2::new(176.0, 150.0);
    assert!(
        !renderer
            .features_at_screen_position(&mut map, probe, "")
            .iter()
            .any(|id| id == "point")
    );
    renderer.set_marker_sizes(crate::map::MarkerSizes {
        global: 225,
        tactical: 200,
        ..Default::default()
    });
    assert!(renderer.has_pending_display_scale_refresh());
    renderer
        .render_display_scale_refresh_step(&mut map, &state, 8)
        .unwrap();
    assert!(
        renderer
            .features_at_screen_position(&mut map, probe, "")
            .iter()
            .any(|id| id == "point")
    );
    map.load_layers();
    gpu.render(&map).unwrap();
    let pixels = gpu.get_image().await.unwrap();
    let ink = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .skip((SIZE * SIZE / 2) as usize)
        .take(SIZE as usize)
        .filter(|p| p[0] < 100)
        .count();
    assert!((61..=72).contains(&ink), "resized point ink {ink}");
}

async fn picture_after_zooming(
    gpu: &mut WgpuRenderer,
    graphic: &MilGraphic,
    resolutions: &[f64],
) -> Vec<u8> {
    let mut map = MapBuilder::default()
        .with_projected_position(Point2::new(0.0, 0.0))
        .with_resolution(resolutions[0])
        .build();
    map.set_size(Size::new(f64::from(SIZE), f64::from(SIZE)));
    let state: MapStateHandle = Arc::new(RwLock::new(MapState::default()));
    let mut renderer = MapRenderer::new();
    renderer
        .render(&mut map, &state, RenderEvent::InitLayers)
        .unwrap();
    renderer
        .render(
            &mut map,
            &state,
            RenderEvent::AddFeature {
                feature: Feature {
                    uid: "graphic".to_owned(),
                    pos: graphic.control_points.first().copied(),
                    geom: Some(Geom::Milgraphic(graphic.clone())),
                    ..Default::default()
                },
                source: FeatureSource::Local,
            },
        )
        .unwrap();
    for resolution in resolutions {
        map.set_view(map.view().clone().with_resolution(*resolution));
        renderer
            .render(&mut map, &state, RenderEvent::RefreshDisplayScale)
            .unwrap();
        while renderer.has_pending_display_scale_refresh() {
            renderer
                .render_display_scale_refresh_step(&mut map, &state, 8)
                .unwrap();
        }
        gpu.render(&map).unwrap();
    }
    gpu.get_image().await.unwrap()
}

#[tokio::test]
async fn zooming_ends_with_the_same_picture_as_drawing_at_that_zoom() {
    crate::text::init_fonts();
    let Some((_turn, mut gpu)) = test_gpu(SIZE).await else {
        eprintln!("skipped: no GPU adapter");
        return;
    };
    gpu.set_background(Color::WHITE);

    let mut different = Vec::new();
    for sample in GraphicSidc::all() {
        let points = sample.sample_points();
        if sample.kind() == GraphicKind::Point || points.len() < 2 {
            continue;
        }
        let mut bounds = BBox::empty();
        for point in &points {
            bounds.expand(point.x, point.y);
        }
        let scale = 15_000.0 / bounds.width().max(bounds.height()).max(1e-9);
        let control_points = points
            .iter()
            .map(|point| {
                let x = (point.x - (bounds.x1() + bounds.x2()) * 0.5) * scale;
                let y = ((bounds.y1() + bounds.y2()) * 0.5 - point.y) * scale;
                let (lat, lon) = web_mercator_to_lat_lon(Point2::new(x, y));
                Point { lat, lon }
            })
            .collect();
        let graphic = MilGraphic {
            route: None,
            drawing_resolution: 100.0,
            width: 0.0,
            sidc: sample.sidc().to_owned(),
            control_points,
        };
        for steps in [[100.0, 90.0, 71.0], [100.0, 110.0, 141.0]] {
            let zoomed = picture_after_zooming(&mut gpu, &graphic, &steps).await;
            let fresh = picture_after_zooming(&mut gpu, &graphic, &steps[2..]).await;
            let changed = zoomed
                .chunks(4)
                .zip(fresh.chunks(4))
                .filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 40))
                .count();
            if changed > 4 {
                different.push((sample.name(), steps[2], changed));
            }
        }
    }
    assert!(different.is_empty(), "{different:?}");
}
