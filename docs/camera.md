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
- **RTP LAN** sends H.264 over local Wi-Fi multicast and protects each RTP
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

Felrax uses H.264/AVC. Android uses the platform `MediaCodec`; Windows and Linux
build the OpenH264 decoder from source through `openh264-rs`. OpenH264 and the
Rust bindings use BSD licenses, but codec patent rights are separate. Cisco's
patent coverage is for its separately distributed binary under the conditions
in its [binary license](https://www.openh264.org/BINARY_LICENSE.txt); Felrax's
source build is not that binary. See the [OpenH264 FAQ](https://www.openh264.org/faq.html)
and [Via Licensing's current AVC/H.264 program](https://www.via-la.com/licensing-programs/avc-h-264/)
for applicable terms. Using H.264 is not prohibited by Felrax's open-source
license, and Felrax does not claim a patent license covers every distribution
or use.

## Source

- [Camera service](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/camera/mod.rs)
- [SRTP-protected RTP receiver](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/camera/rtp.rs)
- [Iroh stream receive path](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/camera/iroh.rs)
- [Camera commands and signals](https://github.com/Somepub/felrax/blob/develop/proto/felrax_command.proto)
