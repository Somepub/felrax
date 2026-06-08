use crossbeam_channel::Sender;
use std::borrow::Cow;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const ALPN: &[u8] = b"felrax-video";

pub fn run_receiver(
    sender_uid: String,
    ticket_bytes: Vec<u8>,
    frame_tx: Sender<crate::rtp_receiver::RgbaFrame>,
    stop: Arc<AtomicBool>,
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
        if let Err(e) = receive(&ticket_bytes, &sender_uid, &frame_tx, &stop).await {
            log::error!("iroh [{sender_uid}] receiver error: {e:#}");
        }
    });
}

fn decode_loop(
    nal_rx: crossbeam_channel::Receiver<Vec<u8>>,
    frame_tx: Sender<crate::rtp_receiver::RgbaFrame>,
    sender_uid: &str,
    stop: Arc<AtomicBool>,
) {
    use rust_h264::decoder::Decoder;
    use rust_h264::nal::{NalUnit, NalUnitType};
    use std::io::Write;

    let mut decoder = Decoder::new();
    let mut frame_count: u64 = 0;
    let mut error_count: u64 = 0;
    let mut nalu_count: u64 = 0;
    let uid = sender_uid.to_string();
    let start = Instant::now();
    let mut last_fps_log = start;
    let mut last_fps_count: u64 = 0;
    let dump_path = std::path::PathBuf::from(format!("iroh_dump_{uid}.h264"));
    let mut dump_file = std::fs::File::create(&dump_path).ok();
    log::info!("iroh [{uid}] dumping raw stream to {}", dump_path.display());
    loop {
        match nal_rx.recv_timeout(Duration::from_millis(200)) {
            Ok(nal) => {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                nalu_count += 1;
                let nal_data = &nal[4..];
                // Write Annex B to dump file.
                if !nal_data.starts_with(&[0, 0, 0, 1]) && !nal_data.starts_with(&[0, 0, 1]) {
                    if let Some(ref mut f) = dump_file {
                        let _ = f.write_all(&[0, 0, 0, 1]);
                    }
                }
                if let Some(ref mut f) = dump_file {
                    let _ = f.write_all(nal_data);
                }
                // Build NAL unit from raw NAL data.
                if nal_data.is_empty() {
                    continue;
                }
                let header = nal_data[0];
                let nal_ref_idc = (header >> 5) & 0x3;
                let nal_unit_type = NalUnitType::from(header & 0x1F);
                // Remove emulation prevention bytes from payload.
                let payload = &nal_data[1..];
                let rbsp = remove_epb(payload);
                let unit = NalUnit {
                    nal_ref_idc,
                    nal_unit_type,
                    rbsp: Cow::Owned(rbsp),
                };
                match decoder.decode_nal(&unit) {
                    Ok(Some(frame)) => {
                        // Only convert if channel has room — skip expensive RGBA conversion
                        // for frames that would just be dropped.
                        if frame_tx.is_full() {
                            continue;
                        }
                        let w = frame.width as usize;
                        let h = frame.height as usize;
                        let rgba = yuv_to_rgba(&frame.y, &frame.u, &frame.v, w, h);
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
                                "rust_h264 [{uid}] err=#{error_count} nalus=#{nalu_count}: {e:?}"
                            );
                        }
                    }
                }
            }
            Err(_) => {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                continue;
            }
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

/// Remove H.264 emulation prevention bytes (0x03 after 0x00 0x00).
fn remove_epb(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut i = 0;
    while i < data.len() {
        if i + 2 < data.len() && data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 3 {
            out.push(0);
            out.push(0);
            i += 3;
        } else {
            out.push(data[i]);
            i += 1;
        }
    }
    out
}

/// Convert YUV 4:2:0 to RGBA.
fn yuv_to_rgba(y: &[u8], u: &[u8], v: &[u8], width: usize, height: usize) -> Vec<u8> {
    let mut rgba = vec![0u8; width * height * 4];
    let cw = width / 2;
    for row in 0..height {
        for col in 0..width {
            let y_val = y[row * width + col] as i32;
            let u_val = u[(row / 2) * cw + col / 2] as i32 - 128;
            let v_val = v[(row / 2) * cw + col / 2] as i32 - 128;
            let r = (y_val + ((409 * v_val + 128) >> 8)).clamp(0, 255) as u8;
            let g = (y_val - ((100 * u_val + 208 * v_val + 128) >> 8)).clamp(0, 255) as u8;
            let b = (y_val + ((516 * u_val + 128) >> 8)).clamp(0, 255) as u8;
            let idx = (row * width + col) * 4;
            rgba[idx] = r;
            rgba[idx + 1] = g;
            rgba[idx + 2] = b;
            rgba[idx + 3] = 255;
        }
    }
    rgba
}

async fn receive(
    ticket_bytes: &[u8],
    sender_uid: &str,
    frame_tx: &Sender<crate::rtp_receiver::RgbaFrame>,
    stop: &Arc<AtomicBool>,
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
    let st = stop.clone();
    std::thread::spawn(move || decode_loop(nal_rx, ft, &uid, st));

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
