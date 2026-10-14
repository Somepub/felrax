use felrax_network_engine::proto::message::Envelope;
use felrax_network_plugin::{DeliverySource, NetworkRuntime, RuntimeSink};
use jni::{
    JNIEnv, JavaVM,
    objects::{GlobalRef, JByteArray, JObject, JString, JValue},
    sys::jlong,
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
    object: GlobalRef,
}

impl Clone for Callback {
    fn clone(&self) -> Self {
        Self {
            vm: self.vm.clone(),
            object: self.object.clone(),
        }
    }
}

impl Callback {
    fn call_inbound(&self, bytes: Vec<u8>, source: DeliverySource) -> bool {
        let Ok(mut env) = self.vm.attach_current_thread_as_daemon() else {
            return false;
        };
        let result = env.with_local_frame(8, |env| {
            let value = env.byte_array_from_slice(&bytes)?;
            let value = JObject::from(value);
            match env.call_method(
                self.object.as_obj(),
                "onInbound",
                "([BI)V",
                &[JValue::Object(&value), JValue::Int(source as i32)],
            ) {
                Ok(_) => Ok(true),
                Err(error) => {
                    if env.exception_check().unwrap_or(false) {
                        let _ = env.exception_clear();
                    }
                    Err(error)
                }
            }
        });
        if result.is_err() && env.exception_check().unwrap_or(false) {
            let _ = env.exception_clear();
        }
        result.unwrap_or(false)
    }

    fn call_generation(&self, method: &str, generation: u64) {
        let Ok(mut env) = self.vm.attach_current_thread_as_daemon() else {
            return;
        };
        let _ = env.with_local_frame(8, |env| {
            match env.call_method(
                self.object.as_obj(),
                method,
                "(J)V",
                &[JValue::Long(generation as i64)],
            ) {
                Ok(_) => Ok(()),
                Err(error) => {
                    if env.exception_check().unwrap_or(false) {
                        let _ = env.exception_clear();
                    }
                    Err(error)
                }
            }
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
pub extern "system" fn Java_ee_felrax_networkplugin_NativeNetworkEngine_nativeStart(
    mut env: JNIEnv,
    _class: JObject,
    address: JString,
    access_token: JString,
    cache_path: JString,
    callback: JObject,
) -> jlong {
    let (Ok(address), Ok(access_token), Ok(cache_path), Ok(vm), Ok(object)) = (
        env.get_string(&address),
        env.get_string(&access_token),
        env.get_string(&cache_path),
        env.get_java_vm(),
        env.new_global_ref(callback),
    ) else {
        return 0;
    };
    let address: String = address.into();
    let access_token: String = access_token.into();
    let cache_path: String = cache_path.into();
    let callback = Callback {
        vm: Arc::new(vm),
        object,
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
                let store = felrax_network_engine::transport::ReplayCacheStore::at(PathBuf::from(
                    cache_path,
                ));
                let config = felrax_network_engine::transport::TransportConfig::new(address)
                    .with_access_token(access_token);
                let plugin =
                    NetworkRuntime::start_with_config(config, Some(store), Arc::new(callback))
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
        return 0;
    };
    let handle = NEXT_HANDLE.fetch_add(1, Ordering::Relaxed).max(1);
    ENGINES.lock().insert(handle, Engine { runtime, stop });
    handle
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_networkplugin_NativeNetworkEngine_nativeSend(
    env: JNIEnv,
    _class: JObject,
    handle: jlong,
    bytes: JByteArray,
) {
    let Ok(bytes) = env.convert_byte_array(&bytes) else {
        return;
    };
    let Ok(envelope) = Envelope::decode(bytes.as_slice()) else {
        return;
    };
    if let Some(runtime) = ENGINES
        .lock()
        .get(&(handle as i64))
        .map(|engine| engine.runtime.clone())
    {
        runtime.send(envelope);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_networkplugin_NativeNetworkEngine_nativeSetHostAvailable(
    _env: JNIEnv,
    _class: JObject,
    handle: jlong,
    available: bool,
) {
    if let Some(runtime) = ENGINES
        .lock()
        .get(&(handle as i64))
        .map(|engine| engine.runtime.clone())
    {
        if available {
            runtime.host_available();
        } else {
            runtime.host_unavailable();
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_networkplugin_NativeNetworkEngine_nativeStop(
    _env: JNIEnv,
    _class: JObject,
    handle: jlong,
) {
    if let Some(engine) = ENGINES.lock().remove(&(handle as i64)) {
        engine.runtime.stop();
        let _ = engine.stop.send(());
    }
}
