import React from "react";
import ReactDOM from "react-dom/client";
import Felrax from "./Felrax";

function App() {
  return (
    <Felrax
      onReady={({ gps, device, bus }) => {
        console.log("Felrax SDK ready", { gps, device, bus });
      }}
      onGps={(loc) => {
        console.log("GPS:", loc.latitude, loc.longitude);
      }}
      style={{
        width: "100vw",
        height: "100vh",
        display: "block",
        position: "relative",
        background: "#1a1a2e",
        color: "#e0e0e0",
        fontFamily: "system-ui",
      }}
    />
  );
}

ReactDOM.createRoot(document.getElementById("root")).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);
