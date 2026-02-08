use anyhow::{Context as _, Result, anyhow};
use prost::Message;
use std::ptr;
use std::sync::Arc;
use tokio::sync::{Mutex, mpsc};
use tokio::time::{Duration, interval};
use uuid::Uuid;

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
        let (ep_ptr, ep_len, _ep_buf) = if let Some(ep) = endpoint {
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

    pub fn send(&mut self, env: &Envelope) -> Result<Envelope> {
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

        let bytes = unsafe { std::slice::from_raw_parts(out_ptr, out_len) }.to_vec();
        unsafe { felrax_sdk::felrax_free(out_ptr, out_len) };

        Ok(Envelope::decode(&*bytes)?)
    }

    pub fn poll(&mut self) -> Result<Option<Envelope>> {
        let mut out_ptr: *mut u8 = ptr::null_mut();
        let mut out_len: usize = 0;

        let rc =
            unsafe { felrax_sdk::felrax_client_poll_event(self.h, &mut out_ptr, &mut out_len) };

        if rc == 1 {
            return Ok(None);
        }
        if rc != 0 {
            return Err(anyhow!("poll failed rc={}", rc));
        }

        let bytes = unsafe { std::slice::from_raw_parts(out_ptr, out_len) }.to_vec();
        unsafe { felrax_sdk::felrax_free(out_ptr, out_len) };

        Ok(Some(Envelope::decode(&*bytes)?))
    }

    pub fn event_to_command(env: Envelope) -> Option<Envelope> {
        let uid = Uuid::new_v4().to_string();

        let ev = match env.body {
            Some(envelope::Body::Event(ev)) => ev,
            _ => return None,
        };

        match ev.ev {
            Some(crate::felrax_message::event::Ev::FeatureAdded(FeatureAdded { feature })) => {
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
            Some(crate::felrax_message::event::Ev::FeatureRemoved(FeatureRemoved {
                uid: removed_uid,
            })) => Some(Envelope {
                version: env.version,
                uid,
                ts: env.ts,
                sender_uid: env.sender_uid,
                body: Some(envelope::Body::Command(Command {
                    cmd: Some(crate::felrax_message::command::Cmd::RemoveFeature(
                        RemoveFeature { uid: removed_uid },
                    )),
                })),
            }),
            _ => None,
        }
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    env_logger::init();

    let bus = Arc::new(Mutex::new(
        Sdk::connect(None).context("connect felrax sdk failed")?,
    ));

    let (bus_tx, mut bus_rx) = mpsc::unbounded_channel::<Envelope>();

    let grpc = grpc::GrpcClient::start("127.0.0.1:50051", {
        let bus_tx = bus_tx.clone();
        move |env| {
            if let Some(cmd) = Sdk::event_to_command(env) {
                let _ = bus_tx.send(cmd);
            }
        }
    })
    .await?;

    let mut tick = interval(Duration::from_millis(5));

    loop {
        tokio::select! {
            Some(cmd) = bus_rx.recv() => {
                let mut b = bus.lock().await;
                let _ = b.send(&cmd);
            }
            _ = tick.tick() => {
                let evt = {
                    let mut b = bus.lock().await;
                    b.poll()
                };

                if let Ok(Some(evt)) = evt {
                    grpc.send(evt);
                }
            }
            _ = tokio::signal::ctrl_c() => {
                break;
            }
        }
    }

    Ok(())
}
