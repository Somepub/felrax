import init, {
  WasmGps,
  WasmDevice,
  WasmBus,
  start_map,
} from "./felrax_core.js";

const _log = console.log.bind(console);
console.log = (...a) => {
  const m = typeof a[0] === "string" ? a[0] : "";
  if (!m.includes("galileo") && !m.includes("Loading http")) _log(...a);
};

const $ = (id) => document.getElementById(id);
console.log("main.js loaded");

await init();
console.log("wasm init done");

const gps = new WasmGps();
const device = new WasmDevice();
const bus = new WasmBus();

window._felrax = {
  pushLocation: (...a) => gps.push_location(...a),
  pushEnvelope: () => {},
};

gps.on_location((loc) => {
  console.log("GPS location:", loc.latitude, loc.longitude);
  $("lat").textContent = loc.latitude.toFixed(6);
  $("lon").textContent = loc.longitude.toFixed(6);
  $("acc").textContent = loc.accuracy.toFixed(1);
  bus.update_gps(loc.latitude, loc.longitude, loc.heading ?? 0);
});

try {
  gps.start();
} catch (e) {
  console.error("GPS start failed:", e);
}
$("cs").textContent = device.callsign;
$("uid").textContent = device.uid;
$("st").textContent = "Ready";

console.log("calling start_map...");
start_map(bus);
