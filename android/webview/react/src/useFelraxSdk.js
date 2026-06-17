import { useEffect, useRef, useState } from "react";

const WASM_URL = "/felrax_core.js";

export function useFelraxSdk() {
  const [ready, setReady] = useState(false);
  const [error, setError] = useState(null);

  useEffect(() => {
    let ok = true;
    (async () => {
      const mod = await import(WASM_URL);
      await mod.default();
      if (!ok) return;

      const gps = new mod.WasmGps();
      const device = new mod.WasmDevice();
      const bus = new mod.WasmBus();
      bus.set_device(device.to_json());

      gps.on_location((loc) =>
        bus.update_gps(loc.latitude, loc.longitude, loc.heading ?? 0),
      );
      bus.on_outgoing((bytes) => window.FelraxNative?.sendToNative(bytes));
      setInterval(() => bus.poll(), 5000);

      window._felrax = {
        pushLocation: (...args) => gps.push_location(...args),
        pushEnvelope: (bytes) => bus.push_envelope(bytes),
        gps,
        device,
        bus,
      };

      if (ok) {
        sdkRef.current = { gps, device, bus };
        setReady(true);
      }
    })().catch((e) => {
      if (ok) setError(e.message);
    });

    return () => {
      ok = false;
    };
  }, []);

  const sdkRef = useRef(null);

  return { ...(sdkRef.current ?? {}), ready, error };
}
