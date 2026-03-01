const path = require("path");
const grpc = require("@grpc/grpc-js");
const protoLoader = require("@grpc/proto-loader");

const PROTO_PATH = path.join(__dirname, "../", "proto", "felrax_message.proto");
const PORT = process.env.PORT || 50051;

const packageDefinition = protoLoader.loadSync(PROTO_PATH, {
  keepCase: true,
  longs: String,
  enums: String,
  defaults: false,
  oneofs: true,
});
const grpcObject = grpc.loadPackageDefinition(packageDefinition);
const felraxGrpc = grpcObject.felrax_message;

// Raw bytes codec — skip all JS object conversion, pass binary through untouched.
const rawCodec = {
  serialize(obj) {
    if (Buffer.isBuffer(obj)) return obj;
    if (obj instanceof Uint8Array) return Buffer.from(obj);
    throw new Error("expected Buffer");
  },
  deserialize(buf) {
    return buf;
  },
};

const blobs = [];
const streams = new Set();

function streamHandler(call) {
  streams.add(call);

  for (const buf of blobs.slice()) {
    try {
      call.write(buf);
    } catch (_) {
      streams.delete(call);
      break;
    }
  }

  call.on("data", (buf) => {
    blobs.push(buf);

    const targets = Array.from(streams);
    console.log("TARGETS:", targets.length);
    for (const c of targets) {
      if (c === call) continue;
      try {
        c.write(buf);
      } catch (err) {
        streams.delete(c);
        try {
          c.end();
        } catch (_) {}
      }
    }
  });

  call.on("end", () => {
    streams.delete(call);
    try {
      call.end();
    } catch (_) {}
  });

  call.on("error", () => streams.delete(call));
  call.on("close", () => streams.delete(call));
}

function sendHandler(call, callback) {
  const buf = call.request;
  blobs.push(buf);

  const targets = Array.from(streams);
  for (const c of targets) {
    try {
      c.write(buf);
    } catch (_) {
      streams.delete(c);
      try {
        c.end();
      } catch (_) {}
    }
  }

  callback(null, { uid: "", ok: true });
}

function startServer() {
  const ServiceDefinition = felraxGrpc.FelraxBus.service;

  // Replace the codec on every method with the raw pass-through codec.
  for (const key of Object.keys(ServiceDefinition)) {
    const m = ServiceDefinition[key];
    m.requestDeserialize = rawCodec.deserialize;
    m.responseSerialize = rawCodec.serialize;
  }

  const server = new grpc.Server();
  server.addService(ServiceDefinition, {
    Stream: streamHandler,
    Send: sendHandler,
  });

  server.bindAsync(
    `0.0.0.0:${PORT}`,
    grpc.ServerCredentials.createInsecure(),
    (err) => {
      if (err) {
        console.error("Bind failed:", err);
        process.exit(1);
      }
      server.start();
      console.log("gRPC server running on port", PORT);
    },
  );
}

startServer();
