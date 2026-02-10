import ctypes as ct
import time

import felrax_message_pb2 as fm
from google.protobuf.timestamp_pb2 import Timestamp

DLL_PATH = r"../../target/debug/felrax_desktop_sdk.dll"

FELRAX_OK = 0
FELRAX_NO_MSG = 1
FELRAX_ERR = -1

lib = ct.WinDLL(DLL_PATH)

c_void_p = ct.c_void_p
c_uint8 = ct.c_uint8
c_size_t = ct.c_size_t
c_int32 = ct.c_int32

lib.felrax_client_connect.argtypes = [ct.POINTER(c_uint8), c_size_t]
lib.felrax_client_connect.restype = c_void_p

lib.felrax_client_send.argtypes = [
    c_void_p,
    ct.POINTER(c_uint8),
    c_size_t,
    ct.POINTER(c_void_p),
    ct.POINTER(c_size_t),
]
lib.felrax_client_send.restype = c_int32

lib.felrax_client_poll_event.argtypes = [
    c_void_p,
    ct.POINTER(c_void_p),
    ct.POINTER(c_size_t),
]
lib.felrax_client_poll_event.restype = c_int32

lib.felrax_free.argtypes = [c_void_p, c_size_t]
lib.felrax_free.restype = None

lib.felrax_client_close.argtypes = [c_void_p]
lib.felrax_client_close.restype = None


def _u8_ptr(b: bytes):
    arr = (c_uint8 * len(b)).from_buffer_copy(b)
    return arr, ct.cast(arr, ct.POINTER(c_uint8))


def connect(endpoint: str | None = None) -> c_void_p:
    print("before inner connect", flush=True)
    if endpoint is None:
        p = ct.POINTER(c_uint8)()
        n = 0
    else:
        b = endpoint.encode("utf-8")
        arr, p = _u8_ptr(b)
        n = len(b)
    h = lib.felrax_client_connect(p, n)
    print("after inner connect", flush=True)
    if not h:
        raise RuntimeError("connect failed")
    return h


def send(client: c_void_p, payload: bytes) -> bytes:
    arr, p = _u8_ptr(payload)
    out_ptr = c_void_p()
    out_len = c_size_t()
    rc = lib.felrax_client_send(
        client, p, len(payload), ct.byref(out_ptr), ct.byref(out_len)
    )
    print("Sent to endpoint:", payload)
    if rc != FELRAX_OK:
        raise RuntimeError(f"send failed rc={rc}")
    try:
        return ct.string_at(out_ptr, out_len.value)
    finally:
        lib.felrax_free(out_ptr, out_len.value)


def poll_event(client: c_void_p) -> bytes | None:
    out_ptr = c_void_p()
    out_len = c_size_t()
    print("Polling event...")
    rc = lib.felrax_client_poll_event(client, ct.byref(out_ptr), ct.byref(out_len))
    if rc == FELRAX_NO_MSG:
        return None
    if rc != FELRAX_OK:
        raise RuntimeError(f"poll_event failed rc={rc}")
    try:
        return ct.string_at(out_ptr, out_len.value)
    finally:
        lib.felrax_free(out_ptr, out_len.value)


def close(client: c_void_p) -> None:
    lib.felrax_client_close(client)


def make_add_feature(uid="cmd-1", feature_uid="feat-1") -> bytes:
    env = fm.Envelope()
    env.version = fm.VERSION_1
    env.uid = uid
    env.sender_uid = "py"

    ts = Timestamp()
    ts.FromSeconds(int(time.time()))
    env.ts.CopyFrom(ts)

    f = env.command.add_feature.feature
    f.uid = feature_uid
    f.pos.lat = 59.437
    f.pos.lon = 24.753
    f.dot.SetInParent()
    f.style.stroke = 1.0
    f.style.size = 4.0
    f.style.fill = True
    f.style.rgba.r = 255
    f.style.rgba.g = 0
    f.style.rgba.b = 0
    f.style.rgba.a = 255

    return env.SerializeToString()


if __name__ == "__main__":
    print("before connect", flush=True)
    c = connect(None)
    print("after connect", flush=True)

    try:
        while True:
            try:
                evt_bytes = poll_event(c)
            except Exception as e:
                print(
                    f"poll_event failed; assuming connection is closed: {e}", flush=True
                )
                break

            if evt_bytes:
                evt_env = fm.Envelope()
                evt_env.ParseFromString(evt_bytes)
                print(evt_env, flush=True)

            time.sleep(0.05)

    except KeyboardInterrupt:
        print("shutdown requested (Ctrl+C)", flush=True)

    finally:
        close(c)
