import ctypes as ct
import json
import os
import time
import uuid

DLL_PATH = r"../../target/debug/felrax_desktop_sdk.dll"
FELRAX_OK = 0
FELRAX_NO_MSG = 1

lib = ct.WinDLL(DLL_PATH)
c_void_p = ct.c_void_p
c_uint8 = ct.c_uint8
c_size_t = ct.c_size_t

lib.felrax_client_connect.argtypes = []
lib.felrax_client_connect.restype = c_void_p
lib.felrax_plugin_request.argtypes = [
    c_void_p,
    ct.POINTER(c_uint8),
    c_size_t,
    ct.POINTER(c_void_p),
    ct.POINTER(c_size_t),
]
lib.felrax_plugin_request.restype = ct.c_int32
lib.felrax_plugin_poll_event.argtypes = [
    c_void_p,
    ct.POINTER(c_void_p),
    ct.POINTER(c_size_t),
]
lib.felrax_plugin_poll_event.restype = ct.c_int32
lib.felrax_free.argtypes = [c_void_p, c_size_t]
lib.felrax_client_close.argtypes = [c_void_p]


def request(client: c_void_p, value: dict) -> dict:
    encoded = json.dumps(value).encode("utf-8")
    input_buffer = (c_uint8 * len(encoded)).from_buffer_copy(encoded)
    out_ptr = c_void_p()
    out_len = c_size_t()
    result = lib.felrax_plugin_request(
        client,
        input_buffer,
        len(encoded),
        ct.byref(out_ptr),
        ct.byref(out_len),
    )
    if result != FELRAX_OK:
        raise RuntimeError(f"plugin request failed: {result}")
    try:
        response = json.loads(ct.string_at(out_ptr, out_len.value))
    finally:
        lib.felrax_free(out_ptr, out_len.value)
    if not response.get("ok"):
        raise RuntimeError(response.get("error"))
    return response


def poll_event(client: c_void_p) -> dict | None:
    out_ptr = c_void_p()
    out_len = c_size_t()
    result = lib.felrax_plugin_poll_event(client, ct.byref(out_ptr), ct.byref(out_len))
    if result == FELRAX_NO_MSG:
        return None
    if result != FELRAX_OK:
        raise RuntimeError(f"plugin event poll failed: {result}")
    try:
        return json.loads(ct.string_at(out_ptr, out_len.value))
    finally:
        lib.felrax_free(out_ptr, out_len.value)


if __name__ == "__main__":
    client = lib.felrax_client_connect()
    if not client:
        raise RuntimeError("unable to connect to Felrax")

    try:
        plugin_id = os.environ.get("FELRAX_PLUGIN_ID", "example.python")
        welcome = request(
            client,
            {
                "requestId": str(uuid.uuid4()),
                "type": "connect",
                "pluginId": plugin_id,
                "apiVersion": 1,
                "token": os.environ.get("FELRAX_PLUGIN_TOKEN"),
                "capabilities": ["groups.read", "map.objects.read"],
            },
        )
        session_id = welcome["sessionId"]
        snapshot = request(
            client,
            {
                "requestId": str(uuid.uuid4()),
                "sessionId": session_id,
                "type": "subscribe",
                "groups": True,
                "mapObjects": True,
                "includeSnapshot": True,
            },
        )
        print(json.dumps(snapshot, indent=2))

        while True:
            event = poll_event(client)
            if event is not None:
                print(json.dumps(event, indent=2))
            time.sleep(0.05)
    except KeyboardInterrupt:
        pass
    finally:
        lib.felrax_client_close(client)
