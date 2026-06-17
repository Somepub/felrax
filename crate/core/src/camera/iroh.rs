use anyhow::{Context, Result};
use crossbeam_channel::Sender;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use super::transport::StreamReceiver;

const ALPN: &[u8] = b"felrax-video";

pub struct IrohStream {
    ticket_bytes: Vec<u8>,
    sender_uid: String,
}

impl IrohStream {
    pub fn new(ticket_bytes: Vec<u8>, sender_uid: String) -> Self {
        Self {
            ticket_bytes,
            sender_uid,
        }
    }
}

impl StreamReceiver for IrohStream {
    fn start(self: Box<Self>, nal_tx: Sender<Vec<u8>>, keep_running: Arc<AtomicBool>) {
        let ticket_bytes = self.ticket_bytes;
        let sender_uid = self.sender_uid;

        std::thread::spawn(move || {
            let rt = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(r) => r,
                Err(e) => {
                    log::error!("[{sender_uid}] tokio: {e}");
                    return;
                }
            };
            rt.block_on(async {
                loop {
                    if !keep_running.load(std::sync::atomic::Ordering::Relaxed) {
                        break;
                    }
                    match receive(&ticket_bytes, &sender_uid, &nal_tx, &keep_running).await {
                        Ok(()) => break,
                        Err(e) => {
                            log::warn!(
                                "[{sender_uid}] receiver error: {e:#}, reconnecting in 2s..."
                            );
                            tokio::time::sleep(Duration::from_secs(2)).await;
                        }
                    }
                }
            });
        });
    }

    fn label(&self) -> &str {
        "IROH"
    }
}

async fn receive(
    ticket_bytes: &[u8],
    sender_uid: &str,
    nal_tx: &Sender<Vec<u8>>,
    keep_running: &Arc<AtomicBool>,
) -> Result<()> {
    let addr: iroh::EndpointAddr = serde_json::from_slice(ticket_bytes).context("parse addr")?;

    log::info!(
        "[{sender_uid}] ticket id={} relays={} ips={}",
        addr.id.fmt_short(),
        addr.relay_urls().count(),
        addr.ip_addrs().count()
    );
    for url in addr.relay_urls() {
        log::info!("[{sender_uid}] relay url: {url}");
    }
    for ip in addr.ip_addrs() {
        log::info!("[{sender_uid}] direct ip: {ip:?}");
    }

    log::info!("[{sender_uid}] connecting (building endpoint)");
    let endpoint = iroh::endpoint::Endpoint::builder(iroh::endpoint::presets::N0)
        .clear_address_lookup()
        .alpns(vec![ALPN.to_vec()])
        .bind()
        .await
        .context("bind")?;

    log::info!(
        "[{sender_uid}] my_node={} target_node={}",
        endpoint.addr().id.fmt_short(),
        addr.id.fmt_short()
    );

    log::info!("[{sender_uid}] connecting to sender (timeout 60s)");
    let conn = tokio::select! {
        result = tokio::time::timeout(Duration::from_secs(60), endpoint.connect(addr, ALPN)) => {
            result
                .context("connect timed out after 60s")?
                .context("connect")?
        }
        _ = async {
            loop {
                tokio::time::sleep(Duration::from_millis(250)).await;
                if !keep_running.load(std::sync::atomic::Ordering::Relaxed) {
                    break;
                }
            }
        } => {
            anyhow::bail!("stopped during connect");
        }
    };
    log::info!("[{sender_uid}] connected");

    let accept_start = std::time::Instant::now();
    let (send, mut recv) = loop {
        if !keep_running.load(std::sync::atomic::Ordering::Relaxed) {
            anyhow::bail!("stopped during accept_bi");
        }
        if accept_start.elapsed() > Duration::from_secs(30) {
            anyhow::bail!("accept_bi overall timeout (30s)");
        }
        match tokio::time::timeout(Duration::from_secs(10), conn.accept_bi()).await {
            Ok(Ok(streams)) => {
                log::info!("[{sender_uid}] stream accepted");
                break streams;
            }
            Ok(Err(e)) => {
                log::warn!("[{sender_uid}] accept_bi error: {e}, retrying...");
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            Err(_) => {
                log::warn!("[{sender_uid}] accept_bi timed out, retrying...");
            }
        }
    };
    let _ = &send;

    let mut buf: Vec<u8> = Vec::with_capacity(65536);
    let mut read_buf = vec![0u8; 65536];
    let mut total_bytes: u64 = 0;
    let mut recv_bytes: u64 = 0;
    let mut last_recv_log = std::time::Instant::now();
    loop {
        if !keep_running.load(std::sync::atomic::Ordering::Relaxed) {
            log::info!("[{sender_uid}] stop flag set, exiting receive loop");
            break;
        }

        let read_res = if total_bytes == 0 {
            tokio::time::timeout(Duration::from_secs(15), recv.read(&mut read_buf)).await
        } else {
            Ok(recv.read(&mut read_buf).await)
        };
        let n = match read_res {
            Ok(Ok(Some(0))) => continue,
            Ok(Ok(Some(n))) => n,
            Ok(Ok(None)) => {
                log::info!("[{sender_uid}] stream closed by remote, will reconnect");
                anyhow::bail!("stream closed by remote");
            }
            Ok(Err(e)) => {
                log::warn!("[{sender_uid}] read error: {e}");
                anyhow::bail!("read error: {e}");
            }
            Err(_) => {
                log::info!("[{sender_uid}] timed out waiting for first frame");
                anyhow::bail!("timed out waiting for first frame from sender");
            }
        };
        total_bytes += n as u64;
        recv_bytes += n as u64;
        buf.extend_from_slice(&read_buf[..n]);

        while buf.len() >= 4 {
            let len = u32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
            if len == 0 || buf.len() < 4 + len {
                break;
            }
            let nal = buf.drain(..4 + len).collect::<Vec<_>>();
            if !keep_running.load(std::sync::atomic::Ordering::Relaxed) {
                break;
            }
            let _ = nal_tx.send(nal);
        }
        let elapsed = last_recv_log.elapsed().as_secs_f64();
        if recv_bytes > 0 && elapsed >= 2.0 {
            log::info!(
                "[{sender_uid}] recv {} kB/s",
                (recv_bytes as f64 / elapsed / 1000.0) as u64
            );
            recv_bytes = 0;
            last_recv_log = std::time::Instant::now();
        }
    }
    log::info!("[{sender_uid}] receive ended");
    Ok(())
}
