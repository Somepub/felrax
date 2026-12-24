//! Map sources handling for profile storage.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OnlineMapSource {
    pub id: uuid::Uuid,
    pub name: String,
    pub layers: Vec<RemoteTileLayer>,
    #[serde(default)]
    pub overlay: bool,
    #[serde(default)]
    pub attribution: String,
    #[serde(default)]
    pub attribution_url: String,
    pub cache_seconds: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RemoteTileLayer {
    pub request: RemoteTileRequest,
    pub min_zoom: u8,
    pub max_zoom: u8,
    pub tile_size: u32,
    pub opacity: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum RemoteTileRequest {
    Template {
        url: String,
        invert_y: bool,
        server_parts: Vec<String>,
    },
    Wms {
        url: String,
        layers: String,
        version: String,
        crs: String,
        format: String,
        styles: String,
        extra: String,
    },
}

pub fn validate_map_url(value: &str) -> Result<(), String> {
    let parsed =
        url::Url::parse(value).map_err(|_| "Enter a valid HTTP or HTTPS URL.".to_owned())?;
    if !matches!(parsed.scheme(), "https" | "http") || parsed.host_str().is_none() {
        return Err("Map servers must use HTTP or HTTPS.".into());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() || parsed.fragment().is_some() {
        return Err("URLs cannot contain a username, password, or fragment.".into());
    }
    Ok(())
}

impl OnlineMapSource {
    pub fn needs_configuration(&self) -> bool {
        self.layers.iter().any(|layer| {
            let url = match &layer.request {
                RemoteTileRequest::Template { url, .. } | RemoteTileRequest::Wms { url, .. } => url,
            };
            ["API_KEY_HERE", "YOUR_API_KEY", "YOUR_ACCESS_TOKEN"]
                .iter()
                .any(|placeholder| url.contains(placeholder))
        })
    }

    pub fn effective_cache_seconds(&self) -> u64 {
        let osm_standard = self.layers.iter().any(|layer| {
            layer
                .tile_url(layer.min_zoom, 0, 0)
                .ok()
                .and_then(|url| url::Url::parse(&url).ok())
                .is_some_and(|url| url.host_str() == Some("tile.openstreetmap.org"))
        });
        if osm_standard {
            self.cache_seconds.max(604800)
        } else {
            self.cache_seconds
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() || self.name.chars().count() > 80 {
            return Err("Use a map name with 1–80 characters.".into());
        }
        if self.layers.is_empty()
            || self.layers.len() > 16
            || !(60..=604800).contains(&self.cache_seconds)
        {
            return Err(
                "A map needs 1–16 layers and a cache duration between one minute and seven days."
                    .into(),
            );
        }
        if self.attribution.len() > 2048 {
            return Err("Attribution is too long.".into());
        }
        if !self.attribution_url.is_empty() {
            validate_map_url(&self.attribution_url)?;
        }
        for layer in &self.layers {
            if layer.min_zoom > layer.max_zoom
                || layer.max_zoom > 23
                || ![256, 512, 1024].contains(&layer.tile_size)
                || !layer.opacity.is_finite()
                || !(0.0..=1.0).contains(&layer.opacity)
            {
                return Err(
                    "Check layer zoom levels (0–23), size (256/512/1024), and opacity (0–1)."
                        .into(),
                );
            }
            match &layer.request {
                RemoteTileRequest::Template {
                    url, server_parts, ..
                } => {
                    if url.len() > 8192
                        || server_parts.len() > 16
                        || server_parts.iter().any(|s| {
                            s.is_empty()
                                || s.len() > 64
                                || !s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
                        })
                    {
                        return Err("Invalid tile URL or server parts.".into());
                    }
                    let mut sample = normalized_template(url);
                    for key in ["z", "x", "y", "q", "-y", "s", "bbox", "bbox-epsg-3857"] {
                        sample = sample.replace(&format!("{{{key}}}"), "0");
                    }
                    if sample.contains(['{', '}']) {
                        return Err("Unknown URL placeholder. Use {z}, {x}, {y}, {-y}, {q}, {s}, or {bbox}.".into());
                    }
                    validate_map_url(&sample)?;
                    if !normalized_template(url).contains("{q}")
                        && !normalized_template(url).contains("{bbox}")
                        && !normalized_template(url).contains("{bbox-epsg-3857}")
                        && !(normalized_template(url).contains("{z}")
                            && normalized_template(url).contains("{x}")
                            && (normalized_template(url).contains("{y}")
                                || normalized_template(url).contains("{-y}")))
                    {
                        return Err(
                            "A tile URL needs tile coordinates or a bounding-box placeholder."
                                .into(),
                        );
                    }
                    if normalized_template(url).contains("{s}") && server_parts.is_empty() {
                        return Err("The URL uses server parts, but none are configured.".into());
                    }
                }
                RemoteTileRequest::Wms {
                    url,
                    layers,
                    version,
                    crs,
                    format,
                    styles,
                    extra,
                } => {
                    validate_map_url(url)?;
                    if url.len() > 8192
                        || layers.len() > 4096
                        || styles.len() > 4096
                        || extra.len() > 8192
                    {
                        return Err("WMS configuration is too long.".into());
                    }
                    if layers.is_empty()
                        || !["1.1.1", "1.3.0"].contains(&version.as_str())
                        || !["EPSG:3857", "EPSG:4326", "CRS:84"].contains(&crs.as_str())
                        || !["image/png", "image/jpeg"].contains(&format.as_str())
                    {
                        return Err("WMS needs layers, version 1.1.1 or 1.3.0, EPSG:3857/4326 or CRS:84, and PNG/JPEG.".into());
                    }
                }
            }
        }
        Ok(())
    }
}

pub fn normalized_template(value: &str) -> String {
    value
        .replace("{$", "{")
        .replace("{serverpart}", "{s}")
        .replace("{quadkey}", "{q}")
        .replace("{TileMatrix}", "{z}")
        .replace("{TileRow}", "{y}")
        .replace("{TileCol}", "{x}")
}

impl RemoteTileLayer {
    pub fn tile_url(&self, z: u8, x: u32, y: u32) -> Result<String, String> {
        if z > 23 || x >= 1u32 << z || y >= 1u32 << z {
            return Err("Tile coordinates are out of range.".into());
        }
        let n = 1u32 << z;
        let flipped = n - 1 - y;
        let extent = 20037508.342789244_f64;
        let span = extent * 2.0 / n as f64;
        let bounds = [
            -extent + x as f64 * span,
            extent - (y + 1) as f64 * span,
            -extent + (x + 1) as f64 * span,
            extent - y as f64 * span,
        ];
        let bbox = |values: [f64; 4]| {
            values
                .iter()
                .map(f64::to_string)
                .collect::<Vec<_>>()
                .join(",")
        };
        match &self.request {
            RemoteTileRequest::Template {
                url,
                invert_y,
                server_parts,
            } => {
                let row = if *invert_y { flipped } else { y };
                let mut q = String::with_capacity(z as usize);
                for bit in (0..z).rev() {
                    q.push(char::from(
                        b'0' + (((x >> bit) & 1) + 2 * ((row >> bit) & 1)) as u8,
                    ));
                }
                let server = if server_parts.is_empty() {
                    ""
                } else {
                    &server_parts[(x as usize + y as usize) % server_parts.len()]
                };
                Ok(normalized_template(url)
                    .replace("{z}", &z.to_string())
                    .replace("{x}", &x.to_string())
                    .replace("{y}", &row.to_string())
                    .replace("{-y}", &flipped.to_string())
                    .replace("{q}", &q)
                    .replace("{s}", server)
                    .replace("{bbox}", &bbox(bounds))
                    .replace("{bbox-epsg-3857}", &bbox(bounds)))
            }
            RemoteTileRequest::Wms {
                url,
                layers,
                version,
                crs,
                format,
                styles,
                extra,
            } => {
                let mut url = url::Url::parse(url).map_err(|_| "Invalid WMS URL".to_owned())?;
                let reserved = [
                    "service",
                    "request",
                    "version",
                    "layers",
                    "styles",
                    "format",
                    "transparent",
                    "width",
                    "height",
                    "srs",
                    "crs",
                    "bbox",
                ];
                let mut pairs: Vec<(String, String)> = url
                    .query_pairs()
                    .map(|(k, v)| (k.into_owned(), v.into_owned()))
                    .filter(|(k, _)| !reserved.contains(&k.to_ascii_lowercase().as_str()))
                    .collect();
                for (key, value) in
                    url::form_urlencoded::parse(extra.trim_start_matches(['?', '&']).as_bytes())
                {
                    if !reserved.contains(&key.to_ascii_lowercase().as_str()) {
                        pairs.push((key.into_owned(), value.into_owned()));
                    }
                }
                url.set_query(None);
                let mut bounds = bounds;
                if crs != "EPSG:3857" {
                    let lon = |v: f64| v / extent * 180.0;
                    let lat = |v: f64| {
                        (v / extent * std::f64::consts::PI)
                            .sinh()
                            .atan()
                            .to_degrees()
                    };
                    bounds = [
                        lon(bounds[0]),
                        lat(bounds[1]),
                        lon(bounds[2]),
                        lat(bounds[3]),
                    ];
                    if version == "1.3.0" && crs == "EPSG:4326" {
                        bounds = [bounds[1], bounds[0], bounds[3], bounds[2]];
                    }
                }
                let size = self.tile_size.to_string();
                let bbox = bbox(bounds);
                let mut query = url.query_pairs_mut();
                query.extend_pairs(pairs);
                query.extend_pairs([
                    ("SERVICE", "WMS"),
                    ("REQUEST", "GetMap"),
                    ("VERSION", version),
                    ("LAYERS", layers),
                    ("STYLES", styles),
                    ("FORMAT", format),
                    ("TRANSPARENT", "TRUE"),
                    ("WIDTH", &size),
                    ("HEIGHT", &size),
                    (if version == "1.3.0" { "CRS" } else { "SRS" }, crs),
                    ("BBOX", &bbox),
                ]);
                drop(query);
                Ok(url.into())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{RemoteTileLayer, RemoteTileRequest, validate_map_url};
    fn layer(request: RemoteTileRequest) -> RemoteTileLayer {
        RemoteTileLayer {
            request,
            min_zoom: 0,
            max_zoom: 18,
            tile_size: 256,
            opacity: 1.0,
        }
    }

    #[test]
    fn atak_templates_support_subdomains_tms_and_quadkeys() {
        let layer = layer(RemoteTileRequest::Template {
            url: "http://{$serverpart}.example.org/{$z}/{$x}/{$y}/{$q}/{-y}".into(),
            invert_y: true,
            server_parts: vec!["a".into(), "b".into(), "c".into()],
        });
        assert_eq!(
            layer.tile_url(3, 4, 2).unwrap(),
            "http://a.example.org/3/4/5/302/5"
        );
        assert!(layer.tile_url(3, 8, 0).is_err());
    }

    #[test]
    fn wms_axis_order_depends_on_version_and_crs() {
        for (version, crs, latitude_first) in [
            ("1.3.0", "EPSG:4326", true),
            ("1.1.1", "EPSG:4326", false),
            ("1.3.0", "CRS:84", false),
        ] {
            let layer = layer(RemoteTileRequest::Wms {
                url: "http://127.0.0.1/wms?token=abc&BBOX=bad&service=old".into(),
                layers: "test:layer".into(),
                version: version.into(),
                crs: crs.into(),
                format: "image/png".into(),
                styles: String::new(),
                extra: "&TRANSPARENT=TRUE&bbox=wrong&custom=value".into(),
            });
            let url = url::Url::parse(&layer.tile_url(2, 1, 2).unwrap()).unwrap();
            let query: std::collections::HashMap<_, _> = url.query_pairs().collect();
            assert_eq!(query["token"], "abc");
            assert_eq!(query["custom"], "value");
            assert_eq!(query["SERVICE"], "WMS");
            let bounds: Vec<f64> = query["BBOX"]
                .split(',')
                .map(|s| s.parse().unwrap())
                .collect();
            assert!((bounds[if latitude_first { 1 } else { 0 }] + 90.0).abs() < 0.0001);
            assert!((bounds[if latitude_first { 0 } else { 1 }] + 66.5132604).abs() < 0.0001);
            assert!(!query.contains_key("bbox"));
        }
    }

    #[test]
    fn url_validation_rejects_non_http_and_embedded_credentials() {
        for url in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "https://user:pass@example.org/map",
            "https://example.org/#secret",
        ] {
            assert!(validate_map_url(url).is_err());
        }
        for url in [
            "http://192.168.1.10:8080/tiles",
            "http://localhost:8000",
            "https://maps.example.org",
        ] {
            assert!(validate_map_url(url).is_ok());
        }
    }
}
