use crossbeam_channel::Sender;
use openh264::formats::YUVSource;
use std::time::Duration;

const ALPN: &[u8] = b"felrax-video";

pub fn run_receiver(
    sender_uid: String,
    ticket_bytes: Vec<u8>,
    frame_tx: Sender<crate::rtp_receiver::RgbaFrame>,
) {
    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
    {
        Ok(r) => r,
        Err(e) => {
            log::error!("iroh [{sender_uid}] tokio: {e}");
            return;
        }
    };
    rt.block_on(async {
        if let Err(e) = receive(&ticket_bytes, &sender_uid, &frame_tx).await {
            log::error!("iroh [{sender_uid}] receiver error: {e:#}");
        }
    });
}

async fn receive(
    ticket_bytes: &[u8],
    sender_uid: &str,
    frame_tx: &Sender<crate::rtp_receiver::RgbaFrame>,
) -> anyhow::Result<()> {
    use anyhow::Context;
    let addr: iroh::EndpointAddr = serde_json::from_slice(ticket_bytes).context("parse addr")?;

    // Log what addresses we received from the sender
    let relay_count = addr.relay_urls().count();
    let ip_count = addr.ip_addrs().count();
    log::info!(
        "iroh [{sender_uid}] ticket: id={}, relays={relay_count}, ips={ip_count}",
        addr.id.fmt_short()
    );

    log::info!("iroh [{sender_uid}] connecting");
    let endpoint = iroh::endpoint::Endpoint::builder(iroh::endpoint::presets::N0)
        .alpns(vec![ALPN.to_vec()])
        .bind()
        .await
        .context("bind")?;

    // Connect with a 30-second timeout — if we can't reach the sender
    // via any path by then, fail cleanly rather than hanging forever.
    let conn = tokio::time::timeout(Duration::from_secs(30), endpoint.connect(addr, ALPN))
        .await
        .context("connect timed out after 30s")?
        .context("connect")?;
    log::info!("iroh [{sender_uid}] connected");

    // Wait for Android to open a bidirectional stream (they call open_bi,
    // we call accept_bi — this direction actually works).
    let (send, mut recv) = tokio::time::timeout(Duration::from_secs(15), conn.accept_bi())
        .await
        .context("accept_bi timed out after 15s")?
        .context("accept_bi")?;
    log::info!("iroh [{sender_uid}] stream accepted, waiting for frames");
    let _ = &send; // keep send half alive

    let mut decoder = openh264::decoder::Decoder::new().context("openh264")?;
    // Incoming buffer — QUIC streams don't preserve write boundaries, so a
    // single read may contain multiple length-prefixed NALs concatenated.
    // We keep a persistent buffer and drain all complete NALs from it each
    // iteration, carrying over any trailing partial data.
    let mut buf: Vec<u8> = Vec::with_capacity(65536);
    let mut frame_count: u64 = 0;
    let mut read_buf = vec![0u8; 65536];
    let mut total_bytes: u64 = 0;
    loop {
        // Time out the very first read — if the sender camera never produces
        // frames we want to know rather than hang silently.
        let read_res = if total_bytes == 0 {
            tokio::time::timeout(Duration::from_secs(15), recv.read(&mut read_buf))
                .await
                .context("timed out waiting for first frame from sender")?
        } else {
            recv.read(&mut read_buf).await
        };
        match read_res.context("read")? {
            Some(0) => continue,
            Some(n) => {
                total_bytes += n as u64;
                // Log first data and then every ~64 KiB
                if total_bytes <= n as u64 || total_bytes % 65536 < n as u64 {
                    log::debug!("iroh [{sender_uid}] rx {} bytes (total {total_bytes})", n);
                }
                buf.extend_from_slice(&read_buf[..n]);
            }
            None => {
                log::info!("iroh [{sender_uid}] stream closed by sender, frames={frame_count}");
                break;
            }
        }
        // Drain all complete length-delimited NALs from buf
        while buf.len() >= 4 {
            let len = u32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
            if len == 0 || buf.len() < 4 + len {
                // Incomplete NAL — wait for more data
                break;
            }
            let nal = buf.drain(..4 + len).collect::<Vec<_>>();
            let nal_data = &nal[4..];
            let mut annexb = Vec::with_capacity(nal_data.len() + 4);
            annexb.extend_from_slice(&[0, 0, 0, 1]);
            annexb.extend_from_slice(nal_data);
            match decoder.decode(&annexb) {
                Ok(Some(yuv)) => {
                    let (w, h) = yuv.dimensions();
                    let mut rgba = vec![0u8; w * h * 4];
                    yuv.write_rgba8(&mut rgba);
                    let _ = frame_tx.try_send(crate::rtp_receiver::RgbaFrame {
                        width: w,
                        height: h,
                        rgba,
                    });
                    frame_count += 1;
                    if frame_count % 100 == 1 {
                        log::info!("iroh [{sender_uid}] decoded frame #{frame_count} ({w}x{h})");
                    }
                }
                Ok(None) => {}
                Err(e) => log::warn!("openh264: {e}"),
            }
        }
    }
    Ok(())
}
