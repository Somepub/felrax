use crate::felrax_message::{Feature, MilGraphic, Point, feature::Geom};
use crate::map::renderer::{FeatureSource, MapRenderer, RenderEvent, RenderReceiver as _};
use crate::map::state::MapState;
use crate::map::{MapStateHandle, web_mercator_to_lat_lon};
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
    (center, resolution): (Point2, f64),
) -> Vec<(i32, i32)> {
    let mut map = MapBuilder::default()
        .with_projected_position(center)
        .with_resolution(resolution)
        .build();
    map.set_size(Size::new(f64::from(SIZE), f64::from(SIZE)));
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
            sidc: sidc.to_owned(),
            control_points: points,
        })),
        ..Default::default()
    };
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
    let Some(mut gpu) = WgpuRenderer::new_with_texture_rt(Size::new(SIZE, SIZE)).await else {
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
async fn marks_stay_connected_at_close_zoom_far_from_the_equator() {
    crate::text::init_fonts();
    let Some(mut gpu) = WgpuRenderer::new_with_texture_rt(Size::new(SIZE, SIZE)).await else {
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
