const $ = (id) => document.getElementById(id);

async function main() {
  const m = await import("../felrax_core.js");
  await m.default();
  const { WasmGps, WasmDevice, WasmBus, start_map } = m;

  const gps = WasmGps.new();
  const device = WasmDevice.new();
  const bus = WasmBus.new();
  bus.set_device(device.to_json());

  window._felrax = {
    pushLocation: (...a) => gps.push_location(...a),
    pushEnvelope: (b) => bus.push_envelope(b),
  };

  gps.on_location((loc) => {
    bus.update_gps(loc.latitude, loc.longitude, loc.heading ?? 0);
    $("lat").textContent = loc.latitude.toFixed(6);
    $("lon").textContent = loc.longitude.toFixed(6);
    $("acc").textContent = loc.accuracy.toFixed(1);
  });

  bus.on_outgoing((bytes) => {
    if (window.FelraxNative) FelraxNative.sendToNative(bytes);
  });

  gps.start();
  $("cs").textContent = device.callsign;
  $("uid").textContent = device.uid;
  $("st").textContent = "Ready";

  start_map(bus);
}

main().catch((e) => {
  $("st").textContent = "Error: " + e.message;
});
