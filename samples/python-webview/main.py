import base64
import collections
import ctypes
import json
import os
import pathlib
import threading
import time

import requests
import webview


FELRAX_OK = 0
FELRAX_NO_MSG = 1
FELRAX_STREAM = 0
FELRAX_HISTORY = 1


class FelraxRuntime(ctypes.Structure):
    pass


class FelraxBuffer(ctypes.Structure):
    _fields_ = [("data", ctypes.POINTER(ctypes.c_ubyte)), ("len", ctypes.c_size_t)]


class Sdk:
    def __init__(self, data_dir):
        library = pathlib.Path(os.environ["FELRAX_DESKTOP_SDK_LIBRARY"])
        self.library = ctypes.CDLL(str(library))
        self.library.felrax_runtime_start.argtypes = [ctypes.c_char_p, ctypes.c_char_p, ctypes.c_bool]
        self.library.felrax_runtime_start.restype = ctypes.POINTER(FelraxRuntime)
        self.library.felrax_runtime_attach_host_transport.argtypes = [ctypes.POINTER(FelraxRuntime), ctypes.c_char_p]
        self.library.felrax_runtime_attach_host_transport.restype = ctypes.c_bool
        self.library.felrax_runtime_request.argtypes = [ctypes.POINTER(FelraxRuntime), ctypes.POINTER(ctypes.c_ubyte), ctypes.c_size_t]
        self.library.felrax_runtime_request.restype = FelraxBuffer
        self.library.felrax_runtime_wait_event.argtypes = [ctypes.POINTER(FelraxRuntime), ctypes.c_uint64, ctypes.c_uint64]
        self.library.felrax_runtime_wait_event.restype = FelraxBuffer
        self.library.felrax_runtime_wait_outbound.argtypes = [ctypes.POINTER(FelraxRuntime), ctypes.c_uint64, ctypes.POINTER(ctypes.POINTER(ctypes.c_ubyte)), ctypes.POINTER(ctypes.c_size_t)]
        self.library.felrax_runtime_wait_outbound.restype = ctypes.c_int32
        self.library.felrax_runtime_deliver_inbound.argtypes = [ctypes.POINTER(FelraxRuntime), ctypes.POINTER(ctypes.c_ubyte), ctypes.c_size_t, ctypes.c_uint32]
        self.library.felrax_runtime_deliver_inbound.restype = ctypes.c_bool
        self.library.felrax_runtime_set_transport_connected.argtypes = [ctypes.POINTER(FelraxRuntime), ctypes.c_bool, ctypes.c_char_p]
        self.library.felrax_runtime_set_transport_connected.restype = ctypes.c_bool
        self.library.felrax_runtime_stop.argtypes = [ctypes.POINTER(FelraxRuntime)]
        self.library.felrax_buffer_free.argtypes = [ctypes.POINTER(ctypes.c_ubyte), ctypes.c_size_t]
        self.runtime = self.library.felrax_runtime_start(str(data_dir).encode(), b"python-webview", True)
        if not self.runtime:
            raise RuntimeError(self.last_error())
        if not self.library.felrax_runtime_attach_host_transport(self.runtime, b"python-rest"):
            raise RuntimeError(self.last_error())

    def last_error(self):
        self.library.felrax_runtime_last_error.restype = ctypes.c_char_p
        return self.library.felrax_runtime_last_error().decode(errors="replace")

    def _take(self, buffer):
        if not buffer.data:
            return None
        value = ctypes.string_at(buffer.data, buffer.len)
        self.library.felrax_buffer_free(buffer.data, buffer.len)
        return value

    def request(self, value):
        data = value.encode()
        payload = (ctypes.c_ubyte * len(data)).from_buffer_copy(data)
        response = self._take(self.library.felrax_runtime_request(self.runtime, payload, len(data)))
        if response is None:
            raise RuntimeError(self.last_error())
        return response.decode()

    def wait_event(self, session_id, timeout_ms):
        value = self._take(self.library.felrax_runtime_wait_event(self.runtime, session_id, timeout_ms))
        return value.decode() if value else None

    def wait_outbound(self, timeout_ms):
        data = ctypes.POINTER(ctypes.c_ubyte)()
        length = ctypes.c_size_t()
        result = self.library.felrax_runtime_wait_outbound(self.runtime, timeout_ms, ctypes.byref(data), ctypes.byref(length))
        if result == FELRAX_NO_MSG:
            return None
        if result != FELRAX_OK:
            raise RuntimeError(self.last_error())
        value = ctypes.string_at(data, length.value)
        self.library.felrax_buffer_free(data, length.value)
        return value

    def deliver(self, value, source):
        payload = (ctypes.c_ubyte * len(value)).from_buffer_copy(value)
        if not self.library.felrax_runtime_deliver_inbound(self.runtime, payload, len(value), source):
            raise RuntimeError(self.last_error())

    def connected(self, value, detail):
        self.library.felrax_runtime_set_transport_connected(self.runtime, value, detail.encode())

    def close(self):
        if self.runtime:
            self.library.felrax_runtime_stop(self.runtime)
            self.runtime = None


class RestTransport:
    def __init__(self, sdk, endpoint):
        self.sdk = sdk
        self.endpoint = endpoint.rstrip("/")
        self.active = True
        self.sent = set()
        self.sent_order = collections.deque()
        self.sent_lock = threading.Lock()
        threading.Thread(target=self._send, daemon=True, name="felrax-python-rest-tx").start()
        threading.Thread(target=self._receive, daemon=True, name="felrax-python-rest-rx").start()

    def _send(self):
        while self.active:
            try:
                value = self.sdk.wait_outbound(1000)
                if value is None:
                    continue
                with self.sent_lock:
                    if value not in self.sent:
                        self.sent.add(value)
                        self.sent_order.append(value)
                    while len(self.sent_order) > 4096:
                        self.sent.remove(self.sent_order.popleft())
                while self.active:
                    try:
                        requests.post(f"{self.endpoint}/v1/envelopes", data=value, headers={"content-type": "application/x-protobuf"}, timeout=10).raise_for_status()
                        self.sdk.connected(True, "REST ready")
                        break
                    except requests.RequestException:
                        self.sdk.connected(False, "REST send unavailable")
                        time.sleep(1)
            except Exception as error:
                print("Felrax REST sender:", error)

    def _receive(self):
        cursor = 0
        history = True
        while self.active:
            try:
                route = "v1/envelopes" if history else "v1/live"
                page = requests.get(f"{self.endpoint}/{route}", params={"afterCursor": cursor, "limit": 1000, "maxBytes": 262144, "waitMs": 25000}, timeout=35).json()
                self.sdk.connected(True, "REST ready")
                for item in page["items"]:
                    cursor = max(cursor, item["cursor"])
                    value = base64.b64decode(item["bytes"])
                    with self.sent_lock:
                        if value in self.sent:
                            self.sent.remove(value)
                            self.sent_order.remove(value)
                            continue
                    self.sdk.deliver(value, FELRAX_HISTORY if history else FELRAX_STREAM)
                if history and (not page.get("hasMore") or cursor >= page.get("highWatermark", cursor)):
                    history = False
            except (requests.RequestException, ValueError) as error:
                self.sdk.connected(False, "REST receive unavailable")
                print("Felrax REST receiver:", error)
                time.sleep(1)
            except Exception as error:
                print("Felrax REST receiver:", error)


class Bridge:
    def __init__(self, sdk):
        self.sdk = sdk

    def plugin_request(self, request_json):
        return self.sdk.request(request_json)

    def wait_plugin_event(self, session_id, timeout_ms):
        return self.sdk.wait_event(session_id, min(timeout_ms, 5000))


def main():
    root = pathlib.Path(__file__).resolve().parents[2]
    web = root / "web" / "felrax-web" / "dist" / "index.html"
    if not web.is_file():
        raise SystemExit("Build the canvas first: npm --prefix web/felrax-web run build:hosted")
    data_dir = pathlib.Path(os.environ.get("FELRAX_DATA_DIR", pathlib.Path.home() / ".felrax-python-webview"))
    data_dir.mkdir(parents=True, exist_ok=True)
    sdk = Sdk(data_dir)
    RestTransport(sdk, os.environ.get("FELRAX_SERVER_URL", "http://212.227.39.208:8080"))
    window = webview.create_window("Felrax Python WebView", web.as_uri(), js_api=Bridge(sdk))
    try:
        webview.start()
    finally:
        sdk.close()


if __name__ == "__main__":
    main()
