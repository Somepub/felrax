mod grpc;

pub mod felrax_message {
    include!(concat!(env!("OUT_DIR"), "/felrax_message.rs"));
}

#[allow(non_upper_case_globals, non_camel_case_types, non_snake_case)]
pub mod felrax_sdk {
    include!(concat!(env!("OUT_DIR"), "/felrax_sdk.rs"));
}

use crate::felrax_message::command::Cmd;
use crate::felrax_message::event::Ev;
use crate::felrax_message::{
    AddFeature, Command, Envelope, PublishWebRtcSignal, RemoveFeature, SendChatMessage,
    SendPicture, UpdateFeature, UpdatePli, UpdateStream, envelope,
};
use anyhow::{Context, Result, anyhow};
use crossbeam_channel::unbounded;
use felrax_sdk::{
    FelraxResult_FELRAX_NO_MSG as FELRAX_NO_MSG, FelraxResult_FELRAX_OK as FELRAX_OK,
};
use log::debug;
use log::{error, info, warn};
use prost::Message;
use std::ptr;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
use std::thread;
use std::time::Duration;
use tokio::sync::mpsc;
use uuid::Uuid;

fn process_envelope(env: Envelope, to_sdk: &crossbeam_channel::Sender<Envelope>) {
    match env.body {
        Some(envelope::Body::Command(_)) => {
            if to_sdk.send(env).is_err() {
                error!("sdk receiver dropped");
            }
        }
        _ => {
            if let Some(cmd) = Sdk::to_host_command(env) {
                if to_sdk.send(cmd).is_err() {
                    error!("sdk receiver dropped");
                }
            }
        }
    }
}

pub struct Sdk {
    handle: *mut std::ffi::c_void,
}

unsafe impl Send for Sdk {}

impl Drop for Sdk {
    fn drop(&mut self) {
        unsafe { felrax_sdk::felrax_client_close(self.handle) }
    }
}

impl Sdk {
    pub fn connect() -> Result<Self> {
        let connection = unsafe { felrax_sdk::felrax_client_connect() };
        if connection.is_null() {
            return Err(anyhow!("failed to connect to felrax host at"));
        }

        Ok(Self { handle: connection })
    }

    pub fn send(&mut self, env: &Envelope) -> Result<Envelope> {
        let mut buf = Vec::with_capacity(env.encoded_len());
        env.encode(&mut buf).context("failed to encode envelope")?;

        let mut out_ptr: *mut u8 = ptr::null_mut();
        let mut out_len: usize = 0;

        let send_res = unsafe {
            felrax_sdk::felrax_client_send(
                self.handle,
                buf.as_ptr(),
                buf.len(),
                &mut out_ptr,
                &mut out_len,
            )
        };

        if send_res != FELRAX_OK {
            return Err(anyhow!("sdk send failed with code {}", send_res));
        }

        let bytes = unsafe { std::slice::from_raw_parts(out_ptr, out_len) }.to_vec();
        unsafe { felrax_sdk::felrax_free(out_ptr, out_len) };

        Envelope::decode(bytes.as_slice()).context("failed to decode response envelope")
    }

    pub fn poll(&mut self) -> Result<Option<Envelope>> {
        let mut out_ptr: *mut u8 = ptr::null_mut();
        let mut out_len: usize = 0;

        let poll_res = unsafe {
            felrax_sdk::felrax_client_poll_event(self.handle, &mut out_ptr, &mut out_len)
        };

        match poll_res {
            FELRAX_OK => {
                let bytes = unsafe { std::slice::from_raw_parts(out_ptr, out_len) }.to_vec();
                unsafe { felrax_sdk::felrax_free(out_ptr, out_len) };
                Ok(Some(
                    Envelope::decode(bytes.as_slice())
                        .context("failed to decode event envelope")?,
                ))
            }
            FELRAX_NO_MSG => Ok(None),
            other => Err(anyhow!("sdk poll failed with code {}", other)),
        }
    }

    pub fn to_host_command(env: Envelope) -> Option<Envelope> {
        if matches!(
            env.body,
            Some(envelope::Body::Command(_) | envelope::Body::Encrypted(_))
        ) {
            return Some(env);
        }

        let event = match env.body {
            Some(envelope::Body::Event(event)) => event,
            _ => return None,
        };

        let cmd = match event.ev? {
            Ev::FeatureAdded(msg) => Cmd::AddFeature(AddFeature {
                feature: msg.feature,
            }),

            Ev::FeatureUpdated(msg) => Cmd::UpdateFeature(UpdateFeature {
                feature: msg.feature,
            }),

            Ev::FeatureRemoved(msg) => Cmd::RemoveFeature(RemoveFeature { uid: msg.uid }),

            Ev::PliUpdated(msg) => Cmd::UpdatePli(UpdatePli {
                location: msg.location,
            }),

            Ev::ChatMessageSent(msg) => Cmd::SendChatMessage(SendChatMessage {
                message: msg.message,
            }),

            Ev::StreamUpdated(msg) => Cmd::UpdateStream(UpdateStream { stream: msg.stream }),

            Ev::WebrtcSignalPublished(msg) => {
                Cmd::PublishWebrtcSignal(PublishWebRtcSignal { signal: msg.signal })
            }

            Ev::PictureSent(msg) => Cmd::SendPicture(SendPicture {
                picture: msg.picture,
            }),
        };

        Some(Envelope {
            version: env.version,
            uid: Uuid::new_v4().to_string(),
            ts: env.ts,
            sender_uid: env.sender_uid,
            group: env.group,
            body: Some(envelope::Body::Command(Command { cmd: Some(cmd) })),
        })
    }
}

fn start_sdk_thread(
    cmd_rx: crossbeam_channel::Receiver<Envelope>,
    to_grpc_tx: mpsc::UnboundedSender<Envelope>,
    connected_tx: mpsc::UnboundedSender<()>,
) {
    use std::collections::VecDeque;

    thread::Builder::new()
        .name("sdk-thread".into())
        .spawn(move || {
            info!("sdk thread started");
            let mut sdk: Option<Sdk> = None;
            let mut pending: VecDeque<Envelope> = VecDeque::new();

            let mut backoff = Duration::from_millis(200);
            let backoff_max = Duration::from_secs(5);
            let mut reconnect_attempts = 0u32;

            loop {
                while let Ok(cmd) = cmd_rx.try_recv() {
                    pending.push_back(cmd);
                }

                if sdk.is_none() {
                    match Sdk::connect() {
                        Ok(s) => {
                            info!("sdk connected");
                            sdk = Some(s);
                            let _ = connected_tx.send(());
                            backoff = Duration::from_millis(200);
                            reconnect_attempts = 0;
                        }
                        Err(e) => {
                            reconnect_attempts += 1;
                            if reconnect_attempts == 1 || reconnect_attempts % 10 == 0 {
                                error!(
                                    "sdk connection failed (attempt {}): {:#}",
                                    reconnect_attempts, e
                                );
                            }
                            thread::sleep(backoff);
                            backoff = (backoff * 2).min(backoff_max);
                            continue;
                        }
                    }
                }

                let mut did_work = false;

                if let Some(s) = sdk.as_mut() {
                    while let Some(cmd) = pending.pop_front() {
                        match s.send(&cmd) {
                            Ok(_) => {
                                did_work = true;
                            }
                            Err(e) => {
                                error!("sdk send failed: {:#}", e);
                                pending.push_front(cmd);
                                sdk = None;
                                break;
                            }
                        }
                    }
                }

                if let Some(s) = sdk.as_mut() {
                    match s.poll() {
                        Ok(Some(evt)) => {
                            if to_grpc_tx.send(evt).is_err() {
                                error!("grpc receiver dropped");
                            }
                            did_work = true;
                        }
                        Ok(None) => {}
                        Err(e) => {
                            error!("sdk poll failed: {:#}", e);
                            sdk = None;
                        }
                    }
                }

                if !did_work {
                    thread::sleep(Duration::from_millis(10));
                }
            }
        })
        .expect("failed to spawn sdk-thread");
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    info!("desktop_network_plugin starting");

    let (to_sdk_tx, to_sdk_rx) = unbounded::<Envelope>();
    let (from_sdk_tx, mut from_sdk_rx) = mpsc::unbounded_channel::<Envelope>();
    let (sdk_connected_tx, mut sdk_connected_rx) = mpsc::unbounded_channel::<()>();
    let (grpc_connected_tx, mut grpc_connected_rx) = mpsc::unbounded_channel::<u64>();

    start_sdk_thread(to_sdk_rx, from_sdk_tx, sdk_connected_tx);

    //let server_addr = "192.168.3.11:50051";
    let server_addr = "212.227.39.208:50051";

    let grpc = grpc::GrpcClient::start(
        server_addr,
        {
            let to_sdk_tx = to_sdk_tx.clone();
            move |env| process_envelope(env, &to_sdk_tx)
        },
        move |generation| {
            let _ = grpc_connected_tx.send(generation);
        },
    )
    .await
    .context("failed to start grpc client")?;

    info!("plugin running");

    let mut sdk_generation = 0_u64;
    let mut grpc_generation = 0_u64;
    let mut fetched_pair = None;
    let replay_epoch = Arc::new(AtomicU64::new(0));

    loop {
        let mut connection_changed = false;
        tokio::select! {
            connected = sdk_connected_rx.recv() => {
                let Some(()) = connected else {
                    warn!("sdk connection notification channel closed");
                    break;
                };
                sdk_generation = sdk_generation.saturating_add(1);
                connection_changed = true;
            }
            connected = grpc_connected_rx.recv() => {
                let Some(generation) = connected else {
                    warn!("grpc connection notification channel closed");
                    break;
                };
                grpc_generation = generation;
                connection_changed = true;
            }
            event = from_sdk_rx.recv() => {
                let Some(evt) = event else {
                    warn!("sdk event channel closed");
                    break;
                };
                debug!("Received sdk event: {:?}", evt);
                grpc.send(evt);
            }
        }

        let connection_pair = (sdk_generation, grpc_generation);
        if connection_changed
            && sdk_generation > 0
            && grpc_generation > 0
            && fetched_pair != Some(connection_pair)
        {
            let replay_id = replay_epoch.fetch_add(1, Ordering::SeqCst) + 1;
            info!(
                "connections ready; refetching full history (sdk={}, grpc={})",
                sdk_generation, grpc_generation
            );
            match grpc::fetch_messages(server_addr, 0, 0).await {
                Ok(messages) => {
                    fetched_pair = Some(connection_pair);
                    let replay_epoch = replay_epoch.clone();
                    let to_sdk_tx = to_sdk_tx.clone();
                    tokio::spawn(async move {
                        for env in messages {
                            if replay_epoch.load(Ordering::SeqCst) != replay_id {
                                info!("superseded history replay stopped");
                                return;
                            }
                            process_envelope(env, &to_sdk_tx);
                            tokio::time::sleep(Duration::from_millis(10)).await;
                        }
                        info!("history replay completed");
                    });
                }
                Err(e) => warn!("history refetch failed: {:#}", e),
            }
        }
    }
    Ok(())
}
