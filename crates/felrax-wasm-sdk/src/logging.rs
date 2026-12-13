//! Logging handling for the WebAssembly SDK.

use std::sync::RwLock;
use wasm_bindgen::prelude::{JsValue, wasm_bindgen};

const DEFAULT_SPEC: &str = "warn,felrax=debug";

struct Directive {
    target: String,
    level: log::LevelFilter,
}

struct Filter {
    default_level: log::LevelFilter,
    directives: Vec<Directive>,
}

impl Filter {
    fn parse(spec: &str) -> Self {
        let mut default_level = log::LevelFilter::Off;
        let mut directives: Vec<Directive> = Vec::new();

        for part in spec.split(',') {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            match part.split_once('=') {
                Some((target, level)) => {
                    if let Some(level) = parse_level(level) {
                        directives.push(Directive {
                            target: target.trim().replace('-', "_"),
                            level,
                        });
                    }
                }
                None => {
                    if let Some(level) = parse_level(part) {
                        default_level = level;
                    }
                }
            }
        }

        directives.sort_by_key(|directive| std::cmp::Reverse(directive.target.len()));

        Self {
            default_level,
            directives,
        }
    }

    fn max_level(&self) -> log::LevelFilter {
        self.directives
            .iter()
            .map(|directive| directive.level)
            .chain(std::iter::once(self.default_level))
            .max()
            .unwrap_or(log::LevelFilter::Off)
    }

    fn level_for(&self, target: &str) -> log::LevelFilter {
        for directive in &self.directives {
            if target.starts_with(directive.target.as_str()) {
                return directive.level;
            }
        }
        self.default_level
    }
}

fn parse_level(value: &str) -> Option<log::LevelFilter> {
    match value.trim().to_ascii_lowercase().as_str() {
        "off" => Some(log::LevelFilter::Off),
        "error" => Some(log::LevelFilter::Error),
        "warn" | "warning" => Some(log::LevelFilter::Warn),
        "info" => Some(log::LevelFilter::Info),
        "debug" => Some(log::LevelFilter::Debug),
        "trace" | "all" => Some(log::LevelFilter::Trace),
        _ => None,
    }
}

static FILTER: RwLock<Option<Filter>> = RwLock::new(None);
static LOGGER: ConsoleLogger = ConsoleLogger;

fn level_for_target(target: &str) -> log::LevelFilter {
    match FILTER.read() {
        Ok(guard) => guard
            .as_ref()
            .map(|filter| filter.level_for(target))
            .unwrap_or(log::LevelFilter::Off),
        Err(_) => log::LevelFilter::Off,
    }
}

struct ConsoleLogger;

impl log::Log for ConsoleLogger {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= level_for_target(metadata.target())
    }

    fn log(&self, record: &log::Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let message = match (record.file(), record.line()) {
            (Some(file), Some(line)) => {
                format!("[{}] {file}:{line}: {}", record.target(), record.args())
            }
            _ => format!("[{}] {}", record.target(), record.args()),
        };
        let value = JsValue::from_str(&message);
        match record.level() {
            log::Level::Error => web_sys::console::error_1(&value),
            log::Level::Warn => web_sys::console::warn_1(&value),
            log::Level::Info => web_sys::console::info_1(&value),
            log::Level::Debug => web_sys::console::log_1(&value),
            log::Level::Trace => web_sys::console::debug_1(&value),
        }
    }

    fn flush(&self) {}
}

fn apply(spec: &str) {
    let filter = Filter::parse(spec);
    let max_level = filter.max_level();
    if let Ok(mut guard) = FILTER.write() {
        *guard = Some(filter);
    }
    log::set_max_level(max_level);
}

fn spec_from_location() -> Option<String> {
    let search = web_sys::window()?.location().search().ok()?;
    let params = web_sys::UrlSearchParams::new_with_str(&search).ok()?;
    params.get("log")
}

pub fn init() {
    apply(&spec_from_location().unwrap_or_else(|| DEFAULT_SPEC.to_owned()));
    let _ = log::set_logger(&LOGGER);
}

#[wasm_bindgen(js_name = setLogFilter)]
pub fn set_log_filter(spec: &str) {
    apply(spec);
}
