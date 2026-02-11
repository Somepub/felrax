const grpc = require("@grpc/grpc-js");
const protoLoader = require("@grpc/proto-loader");
const path = require("path");
const PROTO_PATH = path.join(__dirname, "../", "proto", "felrax_message.proto");
const packageDefinition = protoLoader.loadSync(PROTO_PATH, {
  keepCase: false,
  longs: String,
  enums: String,
  defaults: false,
  oneofs: true,
});
const grpcObject = grpc.loadPackageDefinition(packageDefinition);
const felrax = grpcObject.felrax_message;
const client = new felrax.FelraxBus(
  "localhost:50051",
  grpc.credentials.createInsecure(),
);
const call = client.Stream();
call.on("data", (env) => {
  console.log("RECV:", JSON.stringify(env));
});
call.on("end", () => console.log("stream ended"));
call.on("error", (e) => console.error("stream error", e));
setTimeout(() => {
  const now = Math.floor(Date.now() / 1000);
  const env = {
    version: 1,
    uid: "test-uid-" + Date.now(),
    ts: { seconds: now, nanos: 0 },
    sender_uid: "node-test",
    command: {
      add_feature: { feature: { uid: "f1", pos: { lat: 1.0, lon: 2.0 } } },
    },
  };
  call.write(env);
  console.log("Sent test envelope");
}, 1000);
setTimeout(() => {
  call.end();
}, 20000);
