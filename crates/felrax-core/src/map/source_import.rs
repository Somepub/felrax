//! Map source import for map rendering.

use crate::profile::{OnlineMapSource, RemoteTileLayer, RemoteTileRequest};
use std::io::{Cursor, Read};

pub const MAX_IMPORT_BYTES: usize = 16 * 1024 * 1024;
const MAX_XML_BYTES: usize = 512 * 1024;

#[derive(Clone, Default)]
pub struct MapImportReport {
    pub sources: Vec<OnlineMapSource>,
    pub errors: Vec<String>,
}

pub fn import_map_sources(bytes: &[u8], name: &str) -> Result<MapImportReport, String> {
    if bytes.len() > MAX_IMPORT_BYTES {
        return Err("Map import exceeds 16 MB.".into());
    }
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let mut report = MapImportReport::default();
    if bytes.starts_with(b"PK") {
        let mut archive =
            zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| "Invalid ZIP file.")?;
        if archive.len() > 4096 {
            return Err("ZIP contains too many entries.".into());
        }
        let mut total = 0usize;
        for i in 0..archive.len() {
            let mut file = match archive.by_index(i) {
                Ok(file) => file,
                Err(_) => {
                    report
                        .errors
                        .push(format!("Entry {} is encrypted or damaged.", i + 1));
                    continue;
                }
            };
            let label = file
                .name()
                .map_err(|_| "ZIP contains an invalid file name.")?
                .into_owned();
            if file.is_dir()
                || !label.to_ascii_lowercase().ends_with(".xml")
                || label.eq_ignore_ascii_case("MANIFEST/manifest.xml")
            {
                continue;
            }
            if file.enclosed_name().is_none() || file.size() > MAX_XML_BYTES as u64 {
                report
                    .errors
                    .push(format!("{label}: unsafe path or XML exceeds 512 KB"));
                continue;
            }
            let mut contents = Vec::new();
            file.by_ref()
                .take((MAX_XML_BYTES + 1) as u64)
                .read_to_end(&mut contents)
                .map_err(|_| "Cannot read ZIP entry.")?;
            total = total.saturating_add(contents.len());
            if total > MAX_IMPORT_BYTES {
                return Err("Expanded XML exceeds 16 MB.".into());
            }
            if report.sources.len() >= 256 {
                return Err("Import contains more than 256 map sources.".into());
            }
            add_xml(&contents, &label, &mut report);
        }
    } else if bytes.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{') {
        report.sources.push(tilejson(bytes)?);
    } else {
        add_xml(bytes, name, &mut report);
    }
    if report.sources.is_empty() && report.errors.is_empty() {
        return Err("No ATAK map XML files were found.".into());
    }
    Ok(report)
}

fn add_xml(bytes: &[u8], label: &str, report: &mut MapImportReport) {
    match parse_xml(bytes) {
        Ok(mut source) => {
            source.overlay = source.name.starts_with('+')
                || label.replace('\\', "/").split('/').any(|part| {
                    part.eq_ignore_ascii_case("grg") || part.eq_ignore_ascii_case("overlays")
                });
            if !report
                .sources
                .iter()
                .any(|existing| existing.name == source.name && existing.layers == source.layers)
            {
                report.sources.push(source);
            }
        }
        Err(error) => report.errors.push(format!("{label}: {error}")),
    }
}

fn value<'a>(node: roxmltree::Node<'a, 'a>, name: &str) -> Option<&'a str> {
    node.children()
        .find(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case(name))
        .and_then(|n| n.text())
        .map(str::trim)
}

fn parse_xml(bytes: &[u8]) -> Result<OnlineMapSource, String> {
    if bytes.len() > MAX_XML_BYTES {
        return Err("XML exceeds 512 KB.".into());
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|_| "XML must use UTF-8.")?
        .trim_start_matches('\u{feff}');
    let document = roxmltree::Document::parse_with_options(
        text,
        roxmltree::ParsingOptions {
            allow_dtd: false,
            nodes_limit: 32768,
            ..Default::default()
        },
    )
    .map_err(|e| format!("Invalid map XML: {e}"))?;
    let root = document.root_element();
    if matches!(
        root.tag_name().name(),
        "Capabilities" | "WMS_Capabilities" | "WMT_MS_Capabilities"
    ) {
        return Err("This is a capabilities document. Use Add server map to configure a WMS service or a WMTS tile URL.".into());
    }
    let name = value(root, "name").ok_or("Missing map name.")?.to_owned();
    let layers = xml_layers(root, 0)?;
    let cache_seconds = value(root, "tileUpdate")
        .and_then(|v| v.parse::<u64>().ok())
        .map(|milliseconds| (milliseconds / 1000).clamp(60, 604800))
        .unwrap_or(86400);
    let source = OnlineMapSource {
        id: uuid::Uuid::new_v4(),
        name,
        layers,
        overlay: false,
        attribution: value(root, "attribution").unwrap_or_default().to_owned(),
        attribution_url: value(root, "attributionUrl").unwrap_or_default().to_owned(),
        cache_seconds,
    };
    source.validate()?;
    Ok(source)
}

fn xml_layers(node: roxmltree::Node<'_, '_>, depth: usize) -> Result<Vec<RemoteTileLayer>, String> {
    if depth > 4 {
        return Err("Composite nesting exceeds four levels.".into());
    }
    if node.tag_name().name() == "customMultiLayerMapSource" {
        let container = node
            .children()
            .find(|n| n.has_tag_name("layers"))
            .ok_or("Composite is missing layers.")?;
        let children: Vec<_> = container.children().filter(|n| n.is_element()).collect();
        let alpha: Vec<f32> = value(node, "layersAlpha")
            .unwrap_or("")
            .split(|ch: char| ch == ',' || ch == ';' || ch.is_whitespace())
            .filter(|s| !s.is_empty())
            .map(|s| s.parse::<f32>().map_err(|_| "Invalid layer opacity."))
            .collect::<Result<_, _>>()?;
        if !alpha.is_empty() && alpha.len() != children.len() {
            return Err("Opacity count does not match the layer count.".into());
        }
        let mut layers = Vec::new();
        for (i, child) in children.into_iter().enumerate() {
            for mut layer in xml_layers(child, depth + 1)? {
                layer.opacity *= alpha.get(i).copied().unwrap_or(1.0);
                layers.push(layer);
            }
            if layers.len() > 16 {
                return Err("Composite has more than 16 layers.".into());
            }
        }
        return Ok(layers);
    }
    let number = |name: &str, default: i16| -> Result<u8, String> {
        let value = value(node, name)
            .map(|v| v.parse::<i16>().map_err(|_| format!("Invalid {name}.")))
            .transpose()?
            .unwrap_or(default);
        u8::try_from(value.max(0)).map_err(|_| format!("Invalid {name}."))
    };
    let url = value(node, "url").ok_or("Missing tile URL.")?.to_owned();
    let crs =
        value(node, "coordinateSystem").unwrap_or(if node.has_tag_name("customWmsMapSource") {
            "EPSG:4326"
        } else {
            "EPSG:3857"
        });
    let crs = match crs.to_ascii_uppercase().as_str() {
        "3857" | "EPSG:3857" | "EPSG:900913" => "EPSG:3857",
        "4326" | "EPSG:4326" => "EPSG:4326",
        "CRS:84" => "CRS:84",
        _ => return Err("Unsupported map coordinate system.".into()),
    };
    let request = match node.tag_name().name() {
        "customMapSource" => {
            if crs != "EPSG:3857" { return Err("XYZ sources must use Web Mercator (EPSG:3857).".into()); }
            RemoteTileRequest::Template { url, invert_y: value(node,"invertYCoordinate").unwrap_or("false").eq_ignore_ascii_case("true"), server_parts: value(node,"serverParts").unwrap_or("").split([',',';',' ']).filter(|s| !s.is_empty()).map(str::to_owned).collect() }
        }
        "customWmsMapSource" => {
            let format = value(node,"tileType").unwrap_or("png").to_ascii_lowercase();
            RemoteTileRequest::Wms { url, layers: value(node,"layers").ok_or("Missing WMS layers.")?.to_owned(), version: value(node,"version").unwrap_or("1.1.1").to_owned(), crs: crs.into(), format: match format.as_str() { "jpg" | "jpeg" | "image/jpeg" => "image/jpeg", "png" | "image/png" => "image/png", _ => return Err("Unsupported WMS image format.".into()) }.into(), styles: value(node,"styles").unwrap_or_default().into(), extra: value(node,"additionalparameters").or_else(|| value(node,"aditionalparameters")).unwrap_or_default().into() }
        }
        _ => return Err("Expected customMapSource, customWmsMapSource, or customMultiLayerMapSource. Scripted/encrypted sources are not supported.".into()),
    };
    Ok(vec![RemoteTileLayer {
        request,
        min_zoom: number("minZoom", 0)?,
        max_zoom: number("maxZoom", 18)?,
        tile_size: value(node, "tileSize")
            .unwrap_or("256")
            .parse()
            .map_err(|_| "Invalid tile size.")?,
        opacity: 1.0,
    }])
}

fn tilejson(bytes: &[u8]) -> Result<OnlineMapSource, String> {
    let json: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| "Invalid TileJSON.")?;
    if json.get("vector_layers").is_some() {
        return Err("Imported TileJSON must contain raster image tiles, not vector tiles.".into());
    }
    let url = json
        .get("tiles")
        .and_then(|v| v.as_array())
        .and_then(|v| v.first())
        .and_then(|v| v.as_str())
        .ok_or("TileJSON is missing its tiles array.")?;
    if url
        .split('?')
        .next()
        .is_some_and(|v| v.ends_with(".pbf") || v.ends_with(".mvt"))
    {
        return Err("Vector TileJSON is not supported by this raster importer.".into());
    }
    let mut credit = String::new();
    let mut in_tag = false;
    for ch in json["attribution"].as_str().unwrap_or_default().chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                credit.push(' ');
            }
            _ if !in_tag => credit.push(ch),
            _ => {}
        }
    }
    let source = OnlineMapSource {
        id: uuid::Uuid::new_v4(),
        name: json["name"]
            .as_str()
            .unwrap_or("Imported raster map")
            .into(),
        overlay: false,
        attribution: credit.replace("&copy;", "©").replace("&amp;", "&"),
        attribution_url: String::new(),
        cache_seconds: 86400,
        layers: vec![RemoteTileLayer {
            request: RemoteTileRequest::Template {
                url: url.into(),
                invert_y: json["scheme"].as_str() == Some("tms"),
                server_parts: vec![],
            },
            min_zoom: json["minzoom"]
                .as_u64()
                .unwrap_or(0)
                .try_into()
                .map_err(|_| "Invalid minimum zoom.")?,
            max_zoom: json["maxzoom"]
                .as_u64()
                .unwrap_or(18)
                .try_into()
                .map_err(|_| "Invalid maximum zoom.")?,
            tile_size: json["tileSize"]
                .as_u64()
                .unwrap_or(256)
                .try_into()
                .map_err(|_| "Invalid tile size.")?,
            opacity: 1.0,
        }],
    };
    source.validate()?;
    Ok(source)
}

static SOURCE_ERRORS: std::sync::LazyLock<
    parking_lot::RwLock<std::collections::HashMap<uuid::Uuid, String>>,
> = std::sync::LazyLock::new(Default::default);

pub fn set_source_error(id: uuid::Uuid, error: Option<String>) {
    let mut errors = SOURCE_ERRORS.write();
    if let Some(error) = error {
        errors.insert(id, error);
    } else {
        errors.remove(&id);
    }
}

pub fn source_error(id: uuid::Uuid) -> Option<String> {
    SOURCE_ERRORS.read().get(&id).cloned()
}

pub async fn download_sources(url: &str) -> Result<MapImportReport, String> {
    let client = reqwest::Client::builder()
        .user_agent(concat!(
            "Felrax/",
            env!("CARGO_PKG_VERSION"),
            " (+https://felrax.app; info@felrax.app)"
        ))
        .timeout(std::time::Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 3 || !matches!(attempt.url().scheme(), "http" | "https")
            {
                attempt.stop()
            } else {
                attempt.follow()
            }
        }))
        .build()
        .map_err(|_| "Cannot initialize map downloader.".to_owned())?;
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(|error| format!("Map download failed: {}", error.without_url()))?
        .error_for_status()
        .map_err(|error| format!("Map server rejected the download: {}", error.without_url()))?;
    let resolved = response.url().clone();
    if response
        .content_length()
        .is_some_and(|size| size > MAX_IMPORT_BYTES as u64)
    {
        return Err("Map import exceeds 16 MB.".into());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "Map download was interrupted.")?
    {
        if bytes.len().saturating_add(chunk.len()) > MAX_IMPORT_BYTES {
            return Err("Map import exceeds 16 MB.".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    if bytes.iter().find(|byte| !byte.is_ascii_whitespace()) == Some(&b'{')
        && let Ok(mut json) = serde_json::from_slice::<serde_json::Value>(&bytes)
        && let Some(tiles) = json.get_mut("tiles").and_then(|value| value.as_array_mut())
    {
        for tile in tiles {
            if let Some(template) = tile.as_str()
                && let Ok(joined) = resolved.join(template)
            {
                *tile = serde_json::Value::String(normalize_template_url(joined.as_str()));
            }
        }
        bytes = serde_json::to_vec(&json).map_err(|_| "Cannot read TileJSON.".to_owned())?;
    }
    let mut report = import_map_sources(&bytes, "remote-map.xml")?;
    for source in &mut report.sources {
        for layer in &mut source.layers {
            if let RemoteTileRequest::Template { url, .. } = &mut layer.request
                && let Ok(joined) = resolved.join(url.as_str())
            {
                *url = normalize_template_url(joined.as_str());
            }
        }
        source.validate()?;
    }
    Ok(report)
}

fn normalize_template_url(url: &str) -> String {
    url.replace("%7B", "{")
        .replace("%7D", "}")
        .replace("%7b", "{")
        .replace("%7d", "}")
}

#[cfg(test)]
mod tests {
    use super::{Cursor, RemoteTileRequest, import_map_sources, parse_xml, tilejson};
    const XYZ: &str = r#"<customMapSource><name>Test map</name><url>http://127.0.0.1:8080/{$z}/{$x}/{$y}.png?key=a&amp;b=c</url><minZoom>1</minZoom><maxZoom>18</maxZoom></customMapSource>"#;

    #[test]
    fn imports_atak_xml_and_rejects_entities_scripts_and_invalid_tokens() {
        let source = parse_xml(XYZ.as_bytes()).unwrap();
        assert!(
            source.layers[0]
                .tile_url(2, 1, 2)
                .unwrap()
                .contains("2/1/2.png?key=a&b=c")
        );
        assert!(parse_xml(b"<!DOCTYPE x [<!ENTITY secret SYSTEM 'file:///etc/passwd'>]><customMapSource><name>&secret;</name></customMapSource>").is_err());
        assert!(parse_xml(b"<customScriptMapSource><name>script</name><url>https://example.org</url></customScriptMapSource>").is_err());
        assert!(parse_xml(XYZ.replace("{$y}", "{unknown}").as_bytes()).is_err());
    }

    #[test]
    fn composites_preserve_layer_order_and_alpha() {
        let xml = format!(
            "<customMultiLayerMapSource><name>Composite</name><layersAlpha>1.0 0.5</layersAlpha><layers>{XYZ}{XYZ}</layers></customMultiLayerMapSource>"
        );
        let source = parse_xml(xml.as_bytes()).unwrap();
        assert_eq!(source.layers.len(), 2);
        assert_eq!(source.layers[1].opacity, 0.5);
    }

    #[test]
    fn zip_import_reports_bad_sources_and_marks_grg_overlays() {
        use std::io::Write;
        let mut bytes = Cursor::new(Vec::new());
        let mut zip = zip::ZipWriter::new(&mut bytes);
        for (name, contents) in [
            ("GRG/test.xml", XYZ),
            ("bad.xml", "not XML"),
            ("MANIFEST/manifest.xml", "metadata"),
        ] {
            zip.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(contents.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        let report = import_map_sources(bytes.get_ref(), "test.zip").unwrap();
        assert_eq!(report.sources.len(), 1);
        assert!(report.sources[0].overlay);
        assert_eq!(report.errors.len(), 1);
    }

    #[test]
    fn raster_tilejson_import_and_vector_rejection() {
        let source = tilejson(br#"{"tilejson":"3.0.0","name":"LAN","tiles":["http://localhost:8080/{z}/{x}/{y}.png"],"scheme":"tms","attribution":"<a>Provider</a> &copy; contributors"}"#).unwrap();
        assert!(matches!(
            source.layers[0].request,
            RemoteTileRequest::Template { invert_y: true, .. }
        ));
        assert!(source.attribution.contains("©"));
        assert!(tilejson(br#"{"tiles":["https://example.org/{z}/{x}/{y}.pbf"]}"#).is_err());
    }

    #[test]
    #[ignore = "requires a downloaded ATAK-Maps ZIP supplied via FELRAX_MAP_IMPORT_FIXTURE"]
    fn imports_real_atak_maps_package() {
        let path = std::env::var("FELRAX_MAP_IMPORT_FIXTURE").unwrap();
        let report = import_map_sources(&std::fs::read(path).unwrap(), "atak-maps.zip").unwrap();
        assert!(
            report.sources.len() >= 50,
            "accepted {} sources; errors: {:?}",
            report.sources.len(),
            report.errors
        );
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        for source in &report.sources {
            for layer in &source.layers {
                let z = layer.min_zoom.max(2);
                let url = layer.tile_url(z, 1, 1).unwrap();
                assert!(!url.contains(['{', '}']));
            }
        }
        assert!(report.sources.iter().any(|s| s.layers.len() > 1));
        assert!(report.sources.iter().any(|s| s.overlay));
    }
}
