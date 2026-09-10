# Felrax relay server

The relay stores and forwards opaque Felrax protobuf envelopes. Group encryption and message interpretation remain on the devices.

Run locally:

```sh
FELRAX_ACCESS_TOKEN=change-me cargo run -p felrax-server
```

Run with Docker:

```sh
cd server
cp .env.example .env
mkdir -p caddy/certs
cp /path/to/fullchain.pem caddy/certs/fullchain.pem
cp /path/to/privkey.pem caddy/certs/privkey.pem
docker compose up --build -d
```

The Compose stack contains both Felrax Server and Caddy. Only Caddy publishes
ports 80 and 443. Caddy redirects HTTP to HTTPS, terminates the mounted
certificate, sends gRPC traffic to Felrax on the internal port 50051, and
sends REST and health traffic to the internal port 8080.

Set `FELRAX_DOMAIN` in `.env` to the DNS name that points to this VPS. The
certificate files must be PEM files named `fullchain.pem` and `privkey.pem` in
`server/caddy/certs`. If your certificate provider gives a bundle with a
different layout, copy or convert the full certificate chain and private key
to those two files.

Check the deployment:

```sh
docker compose ps
docker compose logs -f caddy felrax-server
curl https://publicserver.felrax.app/health
```

The native clients use gRPC on port `50051`. The compatibility REST API and health endpoint use port `8080`; `GET /health` returns `ok`.

Configuration:

| Variable | Default |
| --- | --- |
| `FELRAX_GRPC_BIND` | `0.0.0.0:50051` |
| `FELRAX_HTTP_BIND` | `0.0.0.0:8080` |
| `FELRAX_DATABASE` | `felrax-server.sqlite3` |
| `FELRAX_ACCESS_TOKEN` | empty, authentication disabled |
| `FELRAX_MAX_MESSAGE_BYTES` | `4194304` |
| `FELRAX_SUBSCRIBER_CAPACITY` | `2048` |
| `FELRAX_MAX_CONNECTIONS` | `256` |
| `FELRAX_MAX_MESSAGES_PER_SECOND` | `5000` |
| `FELRAX_MAX_MESSAGES_PER_CONNECTION_PER_SECOND` | `100` |
| `FELRAX_RETENTION_DAYS` | `30` |
| `FELRAX_MAX_HISTORY_ENVELOPES` | `1000000` |
| `FELRAX_MAX_HISTORY_BYTES` | `1073741824` |

Set the connection, rate, or history limits to `0` to disable that limit. The
subscriber queue capacity is always kept at least `1`. The public server
should keep the defaults. History limits retain the newest envelopes.

Configure the app with the resulting `https://` endpoint. Caddy supports the
HTTP/2 gRPC traffic required by the native clients.
