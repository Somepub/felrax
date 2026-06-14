FROM rust:1.85-alpine AS builder
RUN apk add --no-cache protoc protobuf-dev musl-dev
WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY proto ./proto
COPY server ./server
RUN cargo build -p felrax-bus-server --release

FROM alpine:3.21
RUN apk add --no-cache ca-certificates
WORKDIR /app
COPY --from=builder /app/target/release/felrax_bus_server .
EXPOSE 50051
CMD ["./felrax_bus_server"]
