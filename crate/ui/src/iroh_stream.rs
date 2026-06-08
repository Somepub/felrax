use crossbeam_channel::Sender;
use openh264::formats::YUVSource;
use std::time::{Duration, Instant};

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

fn decode_loop(
    nal_rx: crossbeam_channel::Receiver<Vec<u8>>,
    frame_tx: Sender<crate::rtp_receiver::RgbaFrame>,
    sender_uid: &str,
) {
    use std::io::Write;
    let mut decoder = match openh264::decoder::Decoder::new() {
        Ok(d) => d,
        Err(e) => {
            log::error!("iroh [{sender_uid}] decoder init: {e}");
            return;
        }
    };
    let mut frame_count: u64 = 0;
    let mut error_count: u64 = 0;
    let mut nalu_count: u64 = 0;
    let uid = sender_uid.to_string();
    let start = Instant::now();
    let mut last_fps_log = start;
    let mut last_fps_count: u64 = 0;
    let mut first = true;
    let dump_path = std::path::PathBuf::from(format!("iroh_dump_{uid}.h264"));
    let mut dump_file = std::fs::File::create(&dump_path).ok();
    log::info!("iroh [{uid}] dumping raw stream to {}", dump_path.display());
    // Accumulate entire bitstream and decode with full context.
    let mut bitstream: Vec<u8> = Vec::with_capacity(2_097_152);
    loop {
        match nal_rx.recv() {
            Ok(nal) => {
                nalu_count += 1;
                let nal_data = &nal[4..];
                let nal_type = nal_data.first().map(|b| b & 0x1F).unwrap_or(99);
                if first || nalu_count <= 5 || nalu_count % 500 == 0 {
                    log::info!(
                        "iroh [{uid}] nal #{nalu_count} chunk={} data={} type={nal_type}",
                        nal.len(),
                        nal_data.len(),
                    );
                    first = false;
                }
                // Write to dump file.
                if !nal_data.starts_with(&[0, 0, 0, 1]) && !nal_data.starts_with(&[0, 0, 1]) {
                    if let Some(ref mut f) = dump_file {
                        let _ = f.write_all(&[0, 0, 0, 1]);
                    }
                    bitstream.extend_from_slice(&[0, 0, 0, 1]);
                }
                if let Some(ref mut f) = dump_file {
                    let _ = f.write_all(nal_data);
                }
                bitstream.extend_from_slice(nal_data);
                // Decode the full accumulated bitstream.
                match decoder.decode(&bitstream) {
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
                        let now = Instant::now();
                        let elapsed = now.duration_since(last_fps_log).as_secs_f64();
                        if elapsed >= 2.0 {
                            let fps = (frame_count - last_fps_count) as f64 / elapsed;
                            log::info!(
                                "iroh [{uid}] decoded={frame_count} fps={fps:.1} nalus={nalu_count} errs={error_count} res={w}x{h}"
                            );
                            last_fps_log = now;
                            last_fps_count = frame_count;
                        }
                    }
                    Ok(None) => {}
                    Err(e) => {
                        error_count += 1;
                        if error_count <= 3 || error_count % 200 == 0 {
                            log::warn!(
                                "openh264 [{uid}] err=#{error_count} nalus=#{nalu_count}: {e}"
                            );
                        }
                    }
                }
            }
            Err(_) => break,
        }
    }
    drop(dump_file);
    let total_s = start.elapsed().as_secs_f64();
    log::info!(
        "iroh [{uid}] decoder ended, frames={frame_count} nalus={nalu_count} errors={error_count} avg_fps={:.1} dump={}",
        frame_count as f64 / total_s.max(0.001),
        dump_path.display()
    );
}

async fn receive(
    ticket_bytes: &[u8],
    sender_uid: &str,
    frame_tx: &Sender<crate::rtp_receiver::RgbaFrame>,
) -> anyhow::Result<()> {
    use anyhow::Context;
    let addr: iroh::EndpointAddr = serde_json::from_slice(ticket_bytes).context("parse addr")?;
    log::info!(
        "iroh [{sender_uid}] ticket id={} relays={} ips={}",
        addr.id.fmt_short(),
        addr.relay_urls().count(),
        addr.ip_addrs().count()
    );

    log::info!("iroh [{sender_uid}] connecting");
    let endpoint = iroh::endpoint::Endpoint::builder(iroh::endpoint::presets::N0)
        .alpns(vec![ALPN.to_vec()])
        .bind()
        .await
        .context("bind")?;

    let conn = tokio::time::timeout(Duration::from_secs(30), endpoint.connect(addr, ALPN))
        .await
        .context("connect timed out after 30s")?
        .context("connect")?;
    log::info!("iroh [{sender_uid}] connected");

    let (send, mut recv) = tokio::time::timeout(Duration::from_secs(15), conn.accept_bi())
        .await
        .context("accept_bi timed out after 15s")?
        .context("accept_bi")?;
    log::info!("iroh [{sender_uid}] stream accepted");
    let _ = &send;

    let (nal_tx, nal_rx) = crossbeam_channel::bounded::<Vec<u8>>(256);
    let ft = frame_tx.clone();
    let uid = sender_uid.to_string();
    std::thread::spawn(move || decode_loop(nal_rx, ft, &uid));

    let mut buf: Vec<u8> = Vec::with_capacity(65536);
    let mut read_buf = vec![0u8; 65536];
    let mut total_bytes: u64 = 0;
    let mut recv_bytes: u64 = 0;
    let mut last_recv_log = std::time::Instant::now();
    loop {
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
                recv_bytes += n as u64;
                buf.extend_from_slice(&read_buf[..n]);
                // Log receive throughput every 2s.
                let now = std::time::Instant::now();
                let elapsed = now.duration_since(last_recv_log).as_secs_f64();
                if elapsed >= 2.0 {
                    log::info!(
                        "iroh [{sender_uid}] recv {} bytes, {} kB/s",
                        recv_bytes,
                        (recv_bytes as f64 / elapsed / 1000.0) as u64
                    );
                    recv_bytes = 0;
                    last_recv_log = now;
                }
            }
            None => {
                log::info!("iroh [{sender_uid}] stream closed");
                break;
            }
        }
        while buf.len() >= 4 {
            let len = u32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
            if len == 0 || buf.len() < 4 + len {
                break;
            }
            let nal = buf.drain(..4 + len).collect::<Vec<_>>();
            let _ = nal_tx.send(nal);
        }
    }
    Ok(())
}
