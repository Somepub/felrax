const path = require("path");
const grpc = require("@grpc/grpc-js");
const protoLoader = require("@grpc/proto-loader");
const protobuf = require("protobufjs");

const PROTO_PATH = path.join(__dirname, "../", "proto", "felrax_message.proto");
const PORT = process.env.PORT || 50051;
const packageDefinition = protoLoader.loadSync(PROTO_PATH, {
  keepCase: false,
  longs: String,
  enums: String,
  defaults: false,
  oneofs: true,
});
const grpcObject = grpc.loadPackageDefinition(packageDefinition);
const felraxGrpc = grpcObject.felrax_message;
let Root = null;

protobuf
  .load(PROTO_PATH)
  .then((root) => {
    Root = root;
  })
  .catch((err) => {
    console.error(err);
    process.exit(1);
  });

const blobs = [];
const streams = new Set();

function broadcastEnvelopeObject(envObj, originCall) {
  for (const call of streams) {
    if (call === originCall) continue;
    try {
      call.write(envObj);
    } catch (e) {
      try {
        call.end();
      } catch (_) {}
      streams.delete(call);
    }
  }
}

function streamHandler(call) {
  streams.add(call);
  if (Root) {
    const EnvelopeType = Root.lookupType("felrax_message.Envelope");
    const rows = blobs.slice();
    for (const buf of rows) {
      try {
        const decoded = EnvelopeType.decode(buf);
        const obj = EnvelopeType.toObject(decoded, {
          longs: String,
          enums: String,
          defaults: false,
        });
        call.write(obj);
      } catch (err) {
        streams.delete(call);
        break;
      }
    }
  }

  call.on("data", (envObj) => {
    console.log("RECV:", JSON.stringify(envObj));
    if (!Root) return;
    try {
      const EnvelopeType = Root.lookupType("felrax_message.Envelope");
      let message;
      try {
        message = EnvelopeType.fromObject(envObj);
      } catch (e) {
        console.error("GOT ENV ERR", e.message || e);
        return;
      }
      const buffer = EnvelopeType.encode(message).finish();
      blobs.push(Buffer.from(buffer));
      const objToSend = EnvelopeType.toObject(message, {
        longs: String,
        enums: String,
        defaults: false,
      });
      console.log("SEND:", JSON.stringify(objToSend));
      const targets = Array.from(streams);
      console.log("TARGETS:", targets.length);
      for (const c of targets) {
        if (c === call) continue;
        try {
          c.write(objToSend);
          console.log("SENT:", JSON.stringify(objToSend));
        } catch (err) {
          streams.delete(c);
          try {
            c.end();
          } catch (_) {}
        }
      }
    } catch (err) {
      console.error(err);
    }
  });

  call.on("end", () => {
    streams.delete(call);
    try {
      call.end();
    } catch (_) {}
  });

  call.on("error", (err) => {
    streams.delete(call);
    console.error(err);
  });

  call.on("close", () => {
    streams.delete(call);
  });
}

function sendHandler(call, callback) {
  if (!Root) {
    callback(new Error("not ready"));
    return;
  }
  try {
    const EnvelopeType = Root.lookupType("felrax_message.Envelope");
    const errMsg = EnvelopeType.verify(call.request);
    if (errMsg) {
      callback(new Error("invalid"));
      return;
    }
    const message = EnvelopeType.create(call.request);
    const buffer = EnvelopeType.encode(message).finish();
    blobs.push(Buffer.from(buffer));
    const objToSend = EnvelopeType.toObject(message, {
      longs: String,
      enums: String,
      defaults: false,
    });
    broadcastEnvelopeObject(objToSend, null);
    callback(null, { uid: call.request.uid || "", ok: true });
    console.log("Message sent successfully");
  } catch (err) {
    callback(err);
  }
}

function startServer() {
  const server = new grpc.Server();
  server.addService(felraxGrpc.FelraxBus.service, {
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
