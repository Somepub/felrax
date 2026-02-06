use std::path::PathBuf;

use anyhow::Context as _;
use felrax_core::felrax_message::{Envelope, RemoveFeature, envelope::Body};
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::sdk::FelraxSdk;

pub mod felrax_message {
    include!(concat!(env!("OUT_DIR"), "/felrax_message.rs"));
}

mod grpc;
mod sdk;

#[tokio::main(flavor = "current_thread")]
async fn main() -> anyhow::Result<()> {
    env_logger::init();

    let sdk_path = PathBuf::from("./");
    let mut bus = FelraxSdk::load_and_connect(sdk_path.to_str().as_deref(), None)
        .context("load/connect felrax sdk failed")?;

    let (bus_tx, mut bus_rx) = mpsc::unbounded_channel::<Envelope>();

    let grpc = grpc::GrpcClient::start("62.65.233.63:50051", {
        let bus_tx = bus_tx.clone();
        move |env| {
            if let Some(cmd) = event_to_command(env) {
                let _ = bus_tx.send(cmd);
            }
        }
    })
    .await?;

    loop {
        tokio::select! {
            Some(cmd) = bus_rx.recv() => {
                let _ = bus.send_fn(&cmd);
            }
            evt = bus.poll_fn() => {
                if let Ok(Some(evt)) = evt {
                    grpc.send(evt);
                } else {
                    tokio::task::yield_now().await;
                }
            }
        }
    }
}

pub fn event_to_command(env: Envelope) -> Option<Envelope> {
    let uid = Uuid::new_v4().to_string();

    if let Some(body) = env.body {
        Some(Envelope {
            uid,
            version: env.version,
            sender_uid: env.sender_uid,
            ts: env.ts,
        })
    } else if let Some(fr) = ev.feature_removed {
        Some(Envelope {
            uid,
            version: env.version,
            sender_uid: env.sender_uid,
            ts: env.ts,
            body: Some(Body::Command(RemoveFeature { uid: fr.uid })),
        })
    } else {
        None
    }
}
