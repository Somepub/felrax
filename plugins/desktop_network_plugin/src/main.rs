use anyhow::{Result, anyhow};
use crossbeam_channel::unbounded;
use log::{debug, error, warn};
use prost::Message;
use std::ptr;
use std::thread;
use std::time::Duration;
use uuid::Uuid;

use tokio::sync::mpsc;

use crate::felrax_message::{
    AddFeature, Command, Envelope, FeatureAdded, FeatureRemoved, RemoveFeature, envelope,
};

pub mod felrax_message {
    include!(concat!(env!("OUT_DIR"), "/felrax_message.rs"));
}

pub mod felrax_sdk {
    include!(concat!(env!("OUT_DIR"), "/felrax_sdk.rs"));
}

#[allow(non_upper_case_globals)]
use felrax_sdk::{
    FelraxResult_FELRAX_NO_MSG as FELRAX_NO_MSG, FelraxResult_FELRAX_OK as FELRAX_OK,
};

mod grpc;

// It is possible to just use ClientInner in rust but sake of example it uses FFI.
// Bridges a gRPC server and the host desktop app via named pipe.
// owns the FFI handle, sends commands from gRPC to host, polls events back.
// runs the gRPC bidirectional stream, forwards events/commands between gRPC and sdk.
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
    pub fn connect(endpoint: Option<&str>) -> Result<Self> {
        let (ep_ptr, ep_len, _buf) = if let Some(ep) = endpoint {
            let b = ep.as_bytes().to_vec();
            (b.as_ptr(), b.len(), Some(b))
        } else {
            (ptr::null(), 0, None)
        };

        let connection = unsafe { felrax_sdk::felrax_client_connect(ep_ptr, ep_len) };
        if connection.is_null() {
            return Err(anyhow!("connect failed"));
        }

        Ok(Self { handle: connection })
    }

    pub fn send(&mut self, env: &Envelope) -> Result<Envelope> {
        let mut buf = Vec::with_capacity(env.encoded_len());
        env.encode(&mut buf)?;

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
            return Err(anyhow!("send failed rc={}", send_res));
        }

        let bytes = unsafe { std::slice::from_raw_parts(out_ptr, out_len) }.to_vec();
        unsafe { felrax_sdk::felrax_free(out_ptr, out_len) };

        Ok(Envelope::decode(bytes.as_slice())?)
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
                Ok(Some(Envelope::decode(bytes.as_slice())?))
            }
            FELRAX_NO_MSG => Ok(None),
            other => Err(anyhow!("poll failed rc={}", other)),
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
                    body: Some(envelope::Body::Command(Command {
                        cmd: Some(crate::felrax_message::command::Cmd::RemoveFeature(
                            RemoveFeature { uid },
                        )),
                    })),
                })
            }
            _ => None,
        }
    }
}

fn start_sdk_thread(
    endpoint: Option<String>,
    cmd_rx: crossbeam_channel::Receiver<Envelope>,
    to_grpc_tx: mpsc::UnboundedSender<Envelope>,
) {
    use std::collections::VecDeque;

    thread::Builder::new()
        .name("sdk-thread".into())
        .spawn(move || {
            let mut sdk: Option<Sdk> = None;
            let mut pending: VecDeque<Envelope> = VecDeque::new();

            let mut backoff = Duration::from_millis(200);
            let backoff_max = Duration::from_secs(2);

            loop {
                while let Ok(cmd) = cmd_rx.try_recv() {
                    pending.push_back(cmd);
                }

                if sdk.is_none() {
                    match Sdk::connect(endpoint.as_deref()) {
                        Ok(s) => {
                            sdk = Some(s);
                            backoff = Duration::from_millis(200);
                        }
                        Err(_) => {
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
                            Ok(_) => did_work = true,
                            Err(_) => {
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
                            let _ = to_grpc_tx.send(evt);
                            did_work = true;
                        }
                        Ok(None) => {}
                        Err(_) => {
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
    env_logger::init();

    let (to_sdk_tx, to_sdk_rx) = unbounded::<Envelope>();
    let (from_sdk_tx, mut from_sdk_rx) = mpsc::unbounded_channel::<Envelope>();

    start_sdk_thread(None, to_sdk_rx, from_sdk_tx);

    let grpc = grpc::GrpcClient::start("127.0.0.1:50051", {
        let to_sdk_tx = to_sdk_tx.clone();
        move |env| {
            if let Some(cmd) = Sdk::event_to_command(env) {
                debug!("Sending command to gRPC -> SDK");
                if to_sdk_tx.send(cmd).is_err() {
                    warn!("to_sdk_tx disconnected");
                }
            }
        }
    })
    .await?;

    while let Some(evt) = from_sdk_rx.recv().await {
        debug!("Received event from SDK -> gRPC");
        grpc.send(evt);
    }

    Ok(())
}
