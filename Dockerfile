FROM rust:1.85-alpine AS builder
RUN apk add --no-cache protoc protobuf-dev musl-dev
WORKDIR /app
COPY . .
RUN cargo build -p felrax-server --release

FROM alpine:3.21
RUN apk add --no-cache ca-certificates
WORKDIR /app
COPY --from=builder /app/target/release/felrax-server .
EXPOSE 50051 8080
CMD ["./felrax-server"]
