# Camera media

Camera signaling and encoded media use different paths. Felrax group commands
can publish stream metadata or signaling details, while the video frames travel
over the selected media transport.

![Camera signaling and media](diagrams/camera-01.svg)

Group commands advertise or signal a stream; encoded video frames follow RTP
multicast or Iroh. Felrax group encryption applies to the signaling command, not
automatically to those media bytes.

## Signaling

`UpdateStream` and `PublishCameraSignal` are application commands. Their payloads
announce streams or exchange signaling metadata. This signaling can use the
configured Felrax group protocol; it does not carry the full video stream through
the group history log.

## Media transport

RTP reception accepts the implemented payload type and handles single NAL units,
aggregation and fragmented NAL assembly. A sequence gap or SSRC change discards
partial fragments, clears queued decoder input and waits for a new IDR keyframe.
Cached SPS/PPS configuration is submitted when restarting decoding. Queue
overflow also returns the receiver to keyframe recovery rather than decoding an
arbitrary suffix of dependent frames. This is a bounded-latency recovery policy.

The multicast address is deterministically derived from stream UID in the
receiver helper. It is a routing address, not an access credential or an
encryption key. The RTP receiver does not apply Felrax group AES-GCM to incoming
UDP media. The Iroh receiver has its own endpoint/stream protocol and recovery
behavior. Evaluate media security and network reachability on that actual
transport path.

## Source

- [Camera service](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/camera/mod.rs)
- [RTP receive, fragmentation and keyframe handling](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/camera/rtp.rs)
- [Iroh stream receive path](https://github.com/Somepub/felrax/blob/develop/crates/felrax-core/src/camera/iroh.rs)
- [Camera commands and signals](https://github.com/Somepub/felrax/blob/develop/proto/felrax_command.proto)
