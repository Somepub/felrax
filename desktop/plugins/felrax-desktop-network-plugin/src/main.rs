use anyhow::{Context, Result, anyhow};
use crossbeam_channel::unbounded;
use log::debug;
use log::{error, info, warn};
use prost::Message;
use std::ptr;
use std::thread;
use std::time::Duration;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

use tokio::sync::mpsc;

use crate::felrax_message::{
    AddFeature, Command, Envelope, FeatureAdded, FeatureRemoved, RemoveFeature, envelope,
};

pub mod felrax_message {
    include!(concat!(env!("OUT_DIR"), "/felrax_message.rs"));
}

#[allow(non_upper_case_globals, non_camel_case_types, non_snake_case)]
pub mod felrax_sdk {
    include!(concat!(env!("OUT_DIR"), "/felrax_sdk.rs"));
}

use felrax_sdk::{
    FelraxResult_FELRAX_NO_MSG as FELRAX_NO_MSG, FelraxResult_FELRAX_OK as FELRAX_OK,
};

mod grpc;

fn process_envelope(env: Envelope, to_sdk: &crossbeam_channel::Sender<Envelope>) {
    match env.body {
        Some(envelope::Body::Command(_)) => {
            if to_sdk.send(env).is_err() {
                error!("sdk receiver dropped");
            }
        }
        _ => {
            if let Some(cmd) = Sdk::event_to_command(env) {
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

    pub fn event_to_command(env: Envelope) -> Option<Envelope> {
        let ev = match env.body {
            Some(envelope::Body::Event(ev)) => ev,
            _ => return None,
        };

        match ev.ev {
            Some(crate::felrax_message::event::Ev::FeatureAdded(FeatureAdded { feature })) => {
                let uid = Uuid::new_v4().to_string();
                let feature = feature?;
                Some(Envelope {
                    version: env.version,
                    uid,
                    ts: env.ts,
                    sender_uid: env.sender_uid,
                    group: env.group,
                    body: Some(envelope::Body::Command(Command {
                        cmd: Some(crate::felrax_message::command::Cmd::AddFeature(
                            AddFeature {
                                feature: Some(feature),
                            },
                        )),
                    })),
                })
            }
            Some(crate::felrax_message::event::Ev::FeatureRemoved(FeatureRemoved { uid })) => {
                Some(Envelope {
                    version: env.version,
                    uid: uid.clone(),
                    ts: env.ts,
                    sender_uid: env.sender_uid,
                    group: env.group,
                    body: Some(envelope::Body::Command(Command {
                        cmd: Some(crate::felrax_message::command::Cmd::RemoveFeature(
                            RemoveFeature { uid },
                        )),
                    })),
                })
            }
            Some(crate::felrax_message::event::Ev::ChatMessage(msg)) => {
                debug!("Received chat message: {:?}", msg);
                return Some(Envelope {
                    version: env.version,
                    uid: env.uid,
                    ts: env.ts,
                    sender_uid: env.sender_uid,
                    group: env.group,
                    body: Some(envelope::Body::Command(Command {
                        cmd: Some(crate::felrax_message::command::Cmd::ChatMessage(msg)),
                    })),
                });
            }
            Some(crate::felrax_message::event::Ev::StreamAnnounce(sa)) => Some(Envelope {
                version: env.version,
                uid: Uuid::new_v4().to_string(),
                ts: env.ts,
                sender_uid: env.sender_uid,
                group: env.group,
                body: Some(envelope::Body::Command(Command {
                    cmd: Some(crate::felrax_message::command::Cmd::StreamAnnounce(sa)),
                })),
            }),
            Some(crate::felrax_message::event::Ev::WebrtcSignal(sig)) => Some(Envelope {
                version: env.version,
                uid: Uuid::new_v4().to_string(),
                ts: env.ts,
                sender_uid: env.sender_uid,
                group: env.group,
                body: Some(envelope::Body::Command(Command {
                    cmd: Some(crate::felrax_message::command::Cmd::WebrtcSignal(sig)),
                })),
            }),
            _ => None,
        }
    }
}

fn start_sdk_thread(
    cmd_rx: crossbeam_channel::Receiver<Envelope>,
    to_grpc_tx: mpsc::UnboundedSender<Envelope>,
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

    start_sdk_thread(to_sdk_rx, from_sdk_tx);

    let server_addr = "192.168.3.3:50051";
    //let server_addr = "212.227.39.208:50051";

    let ten_min_ago = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
        - 10 * 60 * 1000;

    match grpc::fetch_messages(
        server_addr,
        vec![
            "pli".to_string(),
            "chat_message".to_string(),
            "stream_announce".to_string(),
        ],
        ten_min_ago,
        0,
    )
    .await
    {
        Ok(msgs) => {
            for env in msgs {
                process_envelope(env, &to_sdk_tx);
            }
        }
        Err(e) => warn!("fetch not available (old server?): {:#}", e),
    }

    let grpc = grpc::GrpcClient::start(server_addr, {
        let to_sdk_tx = to_sdk_tx.clone();
        move |env| process_envelope(env, &to_sdk_tx)
    })
    .await
    .context("failed to start grpc client")?;

    info!("plugin running");

    while let Some(evt) = from_sdk_rx.recv().await {
        debug!("Received sdk event: {:?}", evt);
        grpc.send(evt);
    }

    warn!("sdk event channel closed");
    Ok(())
}
