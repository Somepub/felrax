use galileo::{
    Color, Map,
    layer::FeatureLayer,
    symbol::{CirclePointSymbol, SimpleContourSymbol},
};
use galileo_types::{cartesian::Point2, geo::Crs, geometry_type::CartesianSpace2d, impls::Contour};

pub(super) fn add_overlays(map: &mut Map) {
    let points: Vec<Point2> = [
        (59.4358, 24.7430),
        (59.4365, 24.7440),
        (59.4371, 24.7451),
        (59.4378, 24.7460),
        (59.4384, 24.7471),
    ]
    .into_iter()
    .map(|(lat, lon)| felrax_core::map::lat_lon_to_web_mercator(lat, lon))
    .collect();
    let line: FeatureLayer<_, _, _, CartesianSpace2d> = FeatureLayer::new(
        vec![Contour::open(points.clone())],
        SimpleContourSymbol::new(Color::rgba(0, 235, 255, 255), 4.0),
        Crs::EPSG3857,
    );
    let markers: FeatureLayer<_, _, _, CartesianSpace2d> = FeatureLayer::new(
        points,
        CirclePointSymbol::new(Color::rgba(255, 208, 48, 255), 13.0),
        Crs::EPSG3857,
    );
    map.layers_mut().push(line);
    map.layers_mut().push(markers);
}
