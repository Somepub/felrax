//! Android network plugin sample.

use felrax_network_engine::proto::message::Envelope;
use felrax_network_plugin::{DeliverySource, NetworkRuntime, RuntimeSink};
use jni::{
    EnvUnowned, JavaVM,
    errors::ThrowRuntimeExAndDefault,
    objects::{Global, JByteArray, JObject, JString, JValue},
    sys::{JNI_TRUE, jboolean, jlong},
};
use parking_lot::Mutex;
use prost::Message as _;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc, LazyLock,
        atomic::{AtomicI64, Ordering},
        mpsc,
    },
    thread,
};
use tokio::sync::oneshot;

static NEXT_HANDLE: AtomicI64 = AtomicI64::new(1);
static ENGINES: LazyLock<Mutex<HashMap<i64, Engine>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

struct Callback {
    vm: Arc<JavaVM>,
    object: Arc<Global<JObject<'static>>>,
}

impl Callback {
    fn call_inbound(&self, bytes: Vec<u8>, source: DeliverySource) -> bool {
        self.vm
            .attach_current_thread_for_scope(|env| -> jni::errors::Result<bool> {
                let result = env.with_local_frame(8, |env| {
                    let value = env.byte_array_from_slice(&bytes)?;
                    let value = JObject::from(value);
                    match env.call_method(
                        self.object.as_obj(),
                        jni::jni_str!("onInbound"),
                        jni::jni_sig!("([BI)V"),
                        &[JValue::Object(&value), JValue::Int(source as i32)],
                    ) {
                        Ok(_) => Ok(true),
                        Err(error) => Err(error),
                    }
                });
                if result.is_err() && env.exception_check() {
                    env.exception_clear();
                }
                Ok(result.unwrap_or(false))
            })
            .unwrap_or(false)
    }

    fn call_generation(&self, method: &str, generation: u64) {
        let _ = self
            .vm
            .attach_current_thread_for_scope(|env| -> jni::errors::Result<()> {
                let result = env.with_local_frame(8, |env| {
                    let method = match method {
                        "onConnected" => jni::jni_str!("onConnected"),
                        _ => jni::jni_str!("onDisconnected"),
                    };
                    env.call_method(
                        self.object.as_obj(),
                        method,
                        jni::jni_sig!("(J)V"),
                        &[JValue::Long(generation as i64)],
                    )
                    .map(|_| ())
                });
                if result.is_err() && env.exception_check() {
                    env.exception_clear();
                }
                Ok(())
            });
    }
}

impl RuntimeSink for Callback {
    fn deliver(&self, envelope: Envelope, source: DeliverySource) -> bool {
        self.call_inbound(envelope.encode_to_vec(), source)
    }

    fn stream_connected(&self, generation: u64) {
        self.call_generation("onConnected", generation);
    }

    fn stream_disconnected(&self, generation: u64) {
        self.call_generation("onDisconnected", generation);
    }
}

struct Engine {
    runtime: NetworkRuntime,
    stop: oneshot::Sender<()>,
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_networkplugin_NativeNetworkEngine_nativeStart<'local>(
    mut unowned_env: EnvUnowned<'local>,
    _class: JObject<'local>,
    address: JString<'local>,
    cache_path: JString<'local>,
    callback: JObject<'local>,
) -> jlong {
    unowned_env
        .with_env(|env| -> jni::errors::Result<jlong> {
            let address = address.try_to_string(env)?;
            let cache_path = cache_path.try_to_string(env)?;
            let callback = Callback {
                vm: Arc::new(env.get_java_vm()?),
                object: Arc::new(env.new_global_ref(callback)?),
            };
            let (ready_tx, ready_rx) = mpsc::sync_channel(1);
            let _ = thread::Builder::new()
                .name("felrax-network-plugin".to_owned())
                .spawn(move || {
                    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                    else {
                        return;
                    };
                    runtime.block_on(async move {
                        let store = felrax_network_engine::transport::ReplayCacheStore::at(
                            PathBuf::from(cache_path),
                        );
                        let config =
                            felrax_network_engine::transport::TransportConfig::new(address);
                        let plugin = NetworkRuntime::start_with_config(
                            config,
                            Some(store),
                            Arc::new(callback),
                        )
                        .await;
                        let Ok(plugin) = plugin else {
                            return;
                        };
                        let (stop_tx, stop_rx) = oneshot::channel();
                        let _ = ready_tx.send((plugin, stop_tx));
                        let _ = stop_rx.await;
                    });
                });
            let Ok((runtime, stop)) = ready_rx.recv() else {
                return Ok(0);
            };
            let handle = NEXT_HANDLE.fetch_add(1, Ordering::Relaxed).max(1);
            ENGINES.lock().insert(handle, Engine { runtime, stop });
            Ok(handle)
        })
        .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_networkplugin_NativeNetworkEngine_nativeSend<'local>(
    mut unowned_env: EnvUnowned<'local>,
    _class: JObject<'local>,
    handle: jlong,
    bytes: JByteArray<'local>,
) {
    unowned_env
        .with_env(|env| -> jni::errors::Result<()> {
            let bytes = env.convert_byte_array(&bytes)?;
            if let Ok(envelope) = Envelope::decode(bytes.as_slice())
                && let Some(runtime) = ENGINES
                    .lock()
                    .get(&handle)
                    .map(|engine| engine.runtime.clone())
            {
                runtime.send(envelope);
            }
            Ok(())
        })
        .resolve::<ThrowRuntimeExAndDefault>();
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_networkplugin_NativeNetworkEngine_nativeSetHostAvailable<
    'local,
>(
    _env: EnvUnowned<'local>,
    _class: JObject<'local>,
    handle: jlong,
    available: jboolean,
) {
    if let Some(runtime) = ENGINES
        .lock()
        .get(&handle)
        .map(|engine| engine.runtime.clone())
    {
        if available == JNI_TRUE {
            runtime.host_available();
        } else {
            runtime.host_unavailable();
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_networkplugin_NativeNetworkEngine_nativeStop<'local>(
    _env: EnvUnowned<'local>,
    _class: JObject<'local>,
    handle: jlong,
) {
    if let Some(engine) = ENGINES.lock().remove(&handle) {
        engine.runtime.stop();
        let _ = engine.stop.send(());
    }
}
