use super::{
    ROUTE_DETOUR_DIRECT_RADIUS_METERS, ROUTE_DETOUR_MAX_INTERIOR_POINTS,
    ROUTE_DETOUR_MIN_PATH_METERS, ROUTE_GAP_BREAK_SECONDS, ROUTE_MAX_ACCURACY_METERS,
    ROUTE_MAX_SPEED_MPS, ROUTE_MIN_DISTANCE_METERS, ROUTE_MIN_INTERVAL_SECONDS,
    ROUTE_SPIKE_EXCURSION_METERS, ROUTE_SPIKE_MAX_DURATION_SECONDS,
    ROUTE_SPIKE_RETURN_RADIUS_METERS, ROUTE_STATIONARY_RADIUS_METERS,
    ROUTE_STATIONARY_WINDOW_SECONDS, RoutePoint, RouteTrack,
};

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn sanitize_track(track: &mut RouteTrack) {
    if track.raw_points.is_empty() {
        track.raw_points = track.points.clone();
    }
    track
        .raw_points
        .sort_by_key(|point| (point.timestamp, point.received_at));
    track.points = build_display_points(&track.raw_points);
}

pub(super) fn insert_raw_point(track: &mut RouteTrack, point: RoutePoint) {
    let insertion = track
        .raw_points
        .binary_search_by_key(&point.timestamp, |existing| existing.timestamp)
        .unwrap_or_else(|index| index);
    let mut first = insertion;
    while first > 0
        && track
            .raw_points
            .get(first - 1)
            .is_some_and(|existing| existing.timestamp == point.timestamp)
    {
        first -= 1;
    }
    let mut end = first;
    while track
        .raw_points
        .get(end)
        .is_some_and(|existing| existing.timestamp == point.timestamp)
    {
        if let Some(existing) = track.raw_points.get_mut(end)
            && existing.latitude == point.latitude
            && existing.longitude == point.longitude
        {
            if point_quality(point) < point_quality(*existing) {
                *existing = point;
            }
            return;
        }
        end += 1;
    }
    track.raw_points.insert(end, point);
}

pub(super) fn build_display_points(raw_points: &[RoutePoint]) -> Vec<RoutePoint> {
    let candidates = deduplicate_observations(raw_points)
        .into_iter()
        .filter(|point| {
            point
                .accuracy
                .is_none_or(|accuracy| accuracy <= ROUTE_MAX_ACCURACY_METERS)
        })
        .collect::<Vec<_>>();
    if candidates.len() == 2 {
        let first = candidates[0];
        let second = candidates[1];
        if should_suppress_stationary(first, second) || !route_points_plausible(first, second) {
            return vec![first];
        }
        return candidates;
    }
    if candidates.len() < 2 {
        return candidates;
    }

    let mut points = Vec::with_capacity(candidates.len());
    for (index, point) in candidates.iter().copied().enumerate() {
        if index > 0 && index + 1 < candidates.len() {
            let previous = candidates[index - 1];
            let next = candidates[index + 1];
            let bypasses = route_points_plausible(previous, next);
            let incoming = route_points_plausible(previous, point);
            let outgoing = route_points_plausible(point, next);
            if bypasses && (!incoming || !outgoing) {
                continue;
            }
        }
        if points
            .last()
            .is_some_and(|previous| should_suppress_stationary(*previous, point))
        {
            continue;
        }
        points.push(point);
    }

    remove_short_return_excursions(&mut points);
    remove_short_detours(&mut points);
    collapse_stationary_clusters(&mut points);
    points
}

fn deduplicate_observations(points: &[RoutePoint]) -> Vec<RoutePoint> {
    let mut result: Vec<RoutePoint> = Vec::with_capacity(points.len());
    for point in points.iter().copied() {
        if let Some(existing) = result.last_mut()
            && existing.timestamp == point.timestamp
        {
            if point_quality(point) < point_quality(*existing)
                || (point_quality(point) == point_quality(*existing)
                    && point.received_at >= existing.received_at)
            {
                *existing = point;
            }
            continue;
        }
        result.push(point);
    }
    result
}

fn remove_short_return_excursions(points: &mut Vec<RoutePoint>) {
    loop {
        let mut removed = false;
        let mut index = 1;
        while index + 1 < points.len() {
            let before = points[index - 1];
            let middle = points[index];
            let after = points[index + 1];
            let direct = distance_meters(before, after);
            let to_middle = distance_meters(before, middle);
            let from_middle = distance_meters(middle, after);
            let duration = after.timestamp.saturating_sub(before.timestamp);
            let low_confidence = middle.accuracy.is_none_or(|accuracy| accuracy >= 40.0)
                && middle.speed_mps.is_none_or(|speed| speed >= 12.0);
            if duration <= ROUTE_SPIKE_MAX_DURATION_SECONDS
                && direct <= ROUTE_SPIKE_RETURN_RADIUS_METERS
                && to_middle >= ROUTE_SPIKE_EXCURSION_METERS
                && from_middle >= ROUTE_SPIKE_EXCURSION_METERS
                && to_middle + from_middle > direct.max(1.0) * 2.5
                && low_confidence
            {
                points.remove(index);
                removed = true;
                continue;
            }
            index += 1;
        }
        if !removed {
            break;
        }
    }
}

fn remove_short_detours(points: &mut Vec<RoutePoint>) {
    let mut start = 0;
    while start + 2 < points.len() {
        let max_end =
            (start + ROUTE_DETOUR_MAX_INTERIOR_POINTS + 1).min(points.len().saturating_sub(1));
        let mut removed = false;
        for end in (start + 2)..=max_end {
            let before = points[start];
            let after = points[end];
            let direct = distance_meters(before, after);
            let duration = after.timestamp.saturating_sub(before.timestamp);
            if direct > ROUTE_DETOUR_DIRECT_RADIUS_METERS
                || duration > ROUTE_SPIKE_MAX_DURATION_SECONDS
            {
                continue;
            }
            let path = points[start..=end]
                .windows(2)
                .map(|pair| distance_meters(pair[0], pair[1]))
                .sum::<f64>();
            if path < ROUTE_DETOUR_MIN_PATH_METERS
                || path <= direct.max(1.0) * 2.5
                || !points[start + 1..end].iter().all(|point| {
                    point.accuracy.is_none_or(|accuracy| accuracy >= 40.0)
                        && point.speed_mps.is_none_or(|speed| speed >= 12.0)
                })
            {
                continue;
            }
            points.drain((start + 1)..end);
            removed = true;
            break;
        }
        if !removed {
            start += 1;
        }
    }
}

fn collapse_stationary_clusters(points: &mut Vec<RoutePoint>) {
    if points.len() < 3 {
        return;
    }
    let mut result = Vec::with_capacity(points.len());
    let mut cluster = Vec::new();
    for point in points.iter().copied() {
        let within_cluster = cluster.first().is_some_and(|first: &RoutePoint| {
            point.timestamp.saturating_sub(first.timestamp) <= ROUTE_STATIONARY_WINDOW_SECONDS
                && distance_meters(*first, point) <= ROUTE_STATIONARY_RADIUS_METERS
        });
        if within_cluster || cluster.is_empty() {
            cluster.push(point);
            continue;
        }
        flush_stationary_cluster(&mut result, &cluster);
        cluster.clear();
        cluster.push(point);
    }
    flush_stationary_cluster(&mut result, &cluster);
    *points = result;
}

fn flush_stationary_cluster(result: &mut Vec<RoutePoint>, cluster: &[RoutePoint]) {
    if cluster.len() < 3 {
        result.extend_from_slice(cluster);
        return;
    }
    let mut representative = cluster.to_vec();
    representative.sort_by(|left, right| {
        left.latitude
            .partial_cmp(&right.latitude)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let latitude = representative[representative.len() / 2].latitude;
    representative.sort_by(|left, right| {
        left.longitude
            .partial_cmp(&right.longitude)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let longitude = representative[representative.len() / 2].longitude;
    let mut first = cluster[0];
    first.latitude = latitude;
    first.longitude = longitude;
    let mut last = *cluster.last().unwrap_or(&first);
    last.latitude = latitude;
    last.longitude = longitude;
    result.push(first);
    if last.timestamp != first.timestamp {
        result.push(last);
    }
}

fn point_quality(point: RoutePoint) -> f64 {
    point.accuracy.unwrap_or(f64::INFINITY)
}

fn should_suppress_stationary(previous: RoutePoint, point: RoutePoint) -> bool {
    point.timestamp >= previous.timestamp
        && point.timestamp.saturating_sub(previous.timestamp) < ROUTE_MIN_INTERVAL_SECONDS
        && distance_meters(previous, point) < ROUTE_MIN_DISTANCE_METERS
}

fn max_speed_mps(left: RoutePoint, right: RoutePoint) -> f64 {
    let _ = (left, right);
    ROUTE_MAX_SPEED_MPS
}

pub fn route_points_connect(left: RoutePoint, right: RoutePoint) -> bool {
    let delta = right.timestamp.saturating_sub(left.timestamp);
    if delta == 0 || delta > ROUTE_GAP_BREAK_SECONDS {
        return false;
    }
    route_points_plausible(left, right)
}

pub fn route_points_uncertain(left: RoutePoint, right: RoutePoint) -> bool {
    let delta = right.timestamp.saturating_sub(left.timestamp);
    if delta == 0 {
        return false;
    }
    if left.accuracy.is_some_and(|accuracy| accuracy > 50.0)
        || right.accuracy.is_some_and(|accuracy| accuracy > 50.0)
    {
        return true;
    }
    let observed_speed = distance_meters(left, right) / delta as f64;
    left.accuracy.is_none()
        && right.accuracy.is_none()
        && observed_speed > 18.0
        && left.speed_mps.is_none()
        && right.speed_mps.is_none()
}

fn route_points_plausible(left: RoutePoint, right: RoutePoint) -> bool {
    let delta = right.timestamp.saturating_sub(left.timestamp);
    if delta == 0 {
        return false;
    }
    let max_distance = max_speed_mps(left, right) * delta as f64 + ROUTE_MIN_DISTANCE_METERS;
    distance_meters(left, right) <= max_distance
}

pub(super) fn distance_meters(a: RoutePoint, b: RoutePoint) -> f64 {
    let earth_radius = 6_371_000.0_f64;
    let lat1 = a.latitude.to_radians();
    let lat2 = b.latitude.to_radians();
    let dlat = (b.latitude - a.latitude).to_radians();
    let dlon = (b.longitude - a.longitude).to_radians();
    let haversine =
        (dlat * 0.5).sin().powi(2) + lat1.cos() * lat2.cos() * (dlon * 0.5).sin().powi(2);
    earth_radius * (2.0 * haversine.sqrt().asin())
}
