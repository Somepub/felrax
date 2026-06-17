import { useEffect, useRef, useState } from "react";
import { useFelraxSdk } from "./useFelraxSdk";

export default function Felrax({ style }) {
  const { gps, device, ready, error } = useFelraxSdk();
  const [loc, setLoc] = useState({});
  const mapRef = useRef(null);

  useEffect(() => {
    if (!gps) return;
    gps.on_location((l) =>
      setLoc({
        lat: l.latitude.toFixed(6),
        lon: l.longitude.toFixed(6),
        acc: l.accuracy.toFixed(1),
        hdg: l.heading ?? null,
      }),
    );
  }, [gps]);

  useEffect(() => {
    const el = mapRef.current;
    if (!el) return;

    el.width = el.clientWidth * devicePixelRatio;
    el.height = el.clientHeight * devicePixelRatio;

    const onResize = () => {
      el.width = el.clientWidth * devicePixelRatio;
      el.height = el.clientHeight * devicePixelRatio;
    };
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);

  if (error)
    return (
      <felrax style={style}>
        <div className="felrax-error">{error}</div>
      </felrax>
    );
  if (!ready)
    return (
      <felrax style={style}>
        <div className="felrax-loading">Loading…</div>
      </felrax>
    );

  return (
    <felrax style={style}>
      <canvas
        ref={mapRef}
        id="felrax-canvas"
        style={{
          position: "absolute",
          inset: 0,
          width: "100%",
          height: "100%",
        }}
      />
      <div
        style={{
          position: "absolute",
          top: 8,
          left: 8,
          right: 8,
          zIndex: 10,
          background: "rgba(0,0,0,0.6)",
          borderRadius: 8,
          padding: 12,
          fontFamily: "system-ui",
          fontSize: 12,
          color: "#e0e0e0",
        }}
      >
        <div
          style={{
            display: "flex",
            justifyContent: "space-between",
            marginBottom: 6,
          }}
        >
          <span>Lat: {loc.lat ?? "--"}</span>
          <span>Lon: {loc.lon ?? "--"}</span>
          <span>Acc: {loc.acc ?? "--"}</span>
          <span>Hdg: {loc.hdg ?? "--"}</span>
        </div>
        <div style={{ display: "flex", justifyContent: "space-between" }}>
          <span>Callsign: {device?.callsign ?? "--"}</span>
          <span>UID: {device?.uid ?? "--"}</span>
        </div>
      </div>
    </felrax>
  );
}
