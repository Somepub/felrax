import init, {
  WasmGps,
  WasmDevice,
  WasmBus,
  start_map,
} from "./felrax_core.js";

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
  $("lat").textContent = loc.latitude.toFixed(6);
  $("lon").textContent = loc.longitude.toFixed(6);
  $("acc").textContent = loc.accuracy.toFixed(1);
  bus.update_gps(loc.latitude, loc.longitude, loc.heading ?? 0);
});

gps.start();
$("cs").textContent = device.callsign;
$("uid").textContent = device.uid;
$("st").textContent = "Ready";

console.log("calling start_map...");
start_map();
