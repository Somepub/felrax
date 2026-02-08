use anyhow::{Context as _, Result, anyhow};
use log::debug;
use prost::Message;
use std::ptr;
use std::thread;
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

mod grpc;

pub struct Sdk {
    h: *mut std::ffi::c_void,
}

impl Drop for Sdk {
    fn drop(&mut self) {
        unsafe { felrax_sdk::felrax_client_close(self.h) }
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

        let h = unsafe { felrax_sdk::felrax_client_connect(ep_ptr, ep_len) };
        if h.is_null() {
            return Err(anyhow!("connect failed"));
        }

        Ok(Self { h })
    }

    pub fn send(&mut self, env: &Envelope) -> Result<()> {
        let mut buf = Vec::with_capacity(env.encoded_len());
        env.encode(&mut buf)?;

        let mut out_ptr: *mut u8 = ptr::null_mut();
        let mut out_len: usize = 0;

        let rc = unsafe {
            felrax_sdk::felrax_client_send(
                self.h,
                buf.as_ptr(),
                buf.len(),
                &mut out_ptr,
                &mut out_len,
            )
        };

        if rc != 0 {
            return Err(anyhow!("send failed rc={}", rc));
        }

        if !out_ptr.is_null() {
            unsafe { felrax_sdk::felrax_free(out_ptr, out_len) };
        }

        Ok(())
    }

    pub fn poll(&mut self) -> Result<Option<Envelope>> {
        let mut out_ptr: *mut u8 = ptr::null_mut();
        let mut out_len: usize = 0;

        let rc =
            unsafe { felrax_sdk::felrax_client_poll_event(self.h, &mut out_ptr, &mut out_len) };

        match rc {
            0 => {
                let bytes = unsafe { std::slice::from_raw_parts(out_ptr, out_len) }.to_vec();
                unsafe { felrax_sdk::felrax_free(out_ptr, out_len) };
                Ok(Some(Envelope::decode(bytes.as_slice())?))
            }
            1 => Ok(None),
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
    mut from_grpc_rx: mpsc::UnboundedReceiver<Envelope>,
    to_grpc_tx: mpsc::UnboundedSender<Envelope>,
) {
    thread::spawn(move || {
        let mut sdk = Sdk::connect(endpoint.as_deref()).unwrap();

        loop {
            while let Ok(cmd) = from_grpc_rx.try_recv() {
                let _ = sdk.send(&cmd);
            }

            match sdk.poll() {
                Ok(Some(evt)) => {
                    let _ = to_grpc_tx.send(evt);
                }
                Ok(None) => {}
                Err(_) => break,
            }

            std::thread::yield_now();
        }
    });
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    env_logger::init();

    let (to_sdk_tx, to_sdk_rx) = mpsc::unbounded_channel::<Envelope>();
    let (from_sdk_tx, mut from_sdk_rx) = mpsc::unbounded_channel::<Envelope>();

    start_sdk_thread(None, to_sdk_rx, from_sdk_tx);

    let grpc = grpc::GrpcClient::start("127.0.0.1:50051", {
        let to_sdk_tx = to_sdk_tx.clone();
        move |env| {
            if let Some(cmd) = Sdk::event_to_command(env) {
                debug!("Sending command to gRPC -> SDK");
                let _ = to_sdk_tx.send(cmd);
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
