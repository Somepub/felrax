# Camera media

Camera signaling and encoded media use different paths. Felrax group commands
can publish stream metadata or signaling details, while the video frames travel
over the selected media transport.

![Camera signaling and media](diagrams/camera-01.svg)

Group commands advertise or signal a stream; encoded video frames follow the
selected media transport. Iroh encrypts media between endpoints. The sender
binds its Iroh endpoint to the Felrax signing identity and only accepts endpoint
identities that are active members of one of the selected Felrax groups. The
sender refreshes that authorization while streaming and closes viewers after
membership is revoked.

## Signaling

`UpdateStream` and `PublishCameraSignal` are application commands. Their payloads
announce streams or exchange signaling metadata. This signaling can use the
configured Felrax group protocol; it does not carry the full video stream through
the group history log.

## Media transport

Felrax offers two media transports:

- **Iroh** sends encrypted video to viewers over direct peer connections or its
  configured relay. Use it across networks or when multicast is unavailable.
- **RTP LAN** sends the selected video codec over local Wi-Fi multicast and protects each RTP
  packet with SRTP AES-128-GCM as specified by [RFC 7714](https://www.rfc-editor.org/rfc/rfc7714).
  Each streaming session uses a fresh master key and salt. The sender publishes
  them as a camera offer inside the selected encrypted Felrax groups; the
  receiver authenticates and decrypts packets with SRTP replay protection.
  The session key is shared with every member of those groups, so members are
  trusted not to forge media packets. Removing a member does not revoke a key
  they have already received; stop and restart the stream to issue a fresh key.
  RTP LAN is available only for Felrax groups using the shared-key protocol.
  Multicast must be permitted by the local network, and this transport does not
  cross routers or the internet.

## Codec licensing

AV1 and VP8 are enabled by default. H.264/AVC is opt-in with the Cargo feature
`codec-h264`; for example, build the desktop app with
`cargo build -p felrax-desktop --features codec-h264`. Android Gradle builds can
enable it with `FELRAX_RUST_FEATURES=codec-h264`.

Android tries available hardware and software `MediaCodec` implementations for
VP8, preferring hardware. Windows,
Linux, and macOS use FFmpeg; desktop VP8 encoding prefers an available VAAPI
encoder and otherwise uses FFmpeg's `libvpx` software encoder. Desktop VP8
decoding uses FFmpeg's software decoder. H.264 and AV1 continue to require the
hardware encoder or decoder paths already supported by the platform. FFmpeg is
not bundled by Felrax.

## Source

- [Camera service](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/camera/mod.rs)
- [SRTP-protected RTP receiver](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/camera/rtp.rs)
- [Iroh stream receive path](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/camera/iroh.rs)
- [Camera commands and signals](https://github.com/Somepub/felrax/blob/develop/proto/felrax_command.proto)
