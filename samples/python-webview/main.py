import collections
import ctypes
import importlib
import os
import pathlib
import subprocess
import sys
import threading
import time
from urllib.parse import urlsplit, urlunsplit

import webview
import websocket


FELRAX_OK = 0
FELRAX_NO_MSG = 1
FELRAX_STREAM = 0
FELRAX_HISTORY = 1


def load_message_proto(root):
    proto_dir = root / "proto"
    generated_dir = pathlib.Path(__file__).resolve().parent / "generated"
    generated_dir.mkdir(parents=True, exist_ok=True)
    subprocess.run(
        [
            sys.executable,
            "-m",
            "grpc_tools.protoc",
            f"-I{proto_dir}",
            f"--python_out={generated_dir}",
            str(proto_dir / "felrax_command.proto"),
            str(proto_dir / "felrax_message.proto"),
        ],
        cwd=root,
        check=True,
    )
    sys.path.insert(0, str(generated_dir))
    return importlib.import_module("felrax_message_pb2")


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
        self.library.felrax_runtime_server_credentials.argtypes = [ctypes.POINTER(FelraxRuntime)]
        self.library.felrax_runtime_server_credentials.restype = FelraxBuffer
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
        if not self.library.felrax_runtime_attach_host_transport(self.runtime, b"python-websocket"):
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

    def server_credentials(self):
        value = self._take(self.library.felrax_runtime_server_credentials(self.runtime))
        if value is None:
            raise RuntimeError(self.last_error())
        return value.decode()

    def close(self):
        if self.runtime:
            self.library.felrax_runtime_stop(self.runtime)
            self.runtime = None


class WebSocketTransport:
    def __init__(self, sdk, endpoint, message_proto):
        self.sdk = sdk
        self.endpoint = websocket_endpoint(endpoint)
        self.message_proto = message_proto
        self.active = True
        self.socket = None
        self.ready = False
        self.request_id = 1
        self.fetch_request_id = None
        self.publish = None
        self.pending = collections.deque()
        self.cursor = 0
        self.store_id = None
        self.state_lock = threading.RLock()
        self.send_lock = threading.Lock()
        self.sent = set()
        self.sent_order = collections.deque()
        self.sent_lock = threading.Lock()
        self.sender_thread = threading.Thread(target=self._send, daemon=True, name="felrax-python-ws-tx")
        self.connection_thread = threading.Thread(target=self._run, daemon=True, name="felrax-python-ws")
        self.sender_thread.start()
        self.connection_thread.start()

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
                with self.state_lock:
                    inflight = self.publish[1] if self.publish else None
                    if value != inflight and value not in self.pending:
                        self.pending.append(value)
                    socket = self.socket if self.ready else None
                if socket:
                    self._send_next_publish(socket)
            except Exception as error:
                print("Felrax WebSocket sender:", error)

    def _run(self):
        retry_delay = 1
        while self.active:
            try:
                app = websocket.WebSocketApp(
                    self.endpoint,
                    subprotocols=["felrax.protobuf.v2"],
                    on_open=self._on_open,
                    on_message=self._on_message,
                    on_error=self._on_error,
                    on_close=self._on_close,
                )
                app.run_forever(ping_interval=20, ping_timeout=10, suppress_origin=True)
            except Exception as error:
                print("Felrax WebSocket connection:", error)
            if self.active:
                self.sdk.connected(False, "WebSocket reconnecting")
                time.sleep(retry_delay)
                retry_delay = min(retry_delay * 2, 30)

    def _next_request_id(self):
        value = self.request_id
        self.request_id = 1 if value >= 0xFFFFFFFF else value + 1
        return value

    def _send_frame(self, socket, frame):
        try:
            with self.send_lock:
                socket.send(frame.SerializeToString(), opcode=websocket.ABNF.OPCODE_BINARY)
            return True
        except Exception as error:
            print("Felrax WebSocket send:", error)
            socket.close()
            return False

    def _on_open(self, socket):
        with self.state_lock:
            self.socket = socket
            self.ready = False
            self.fetch_request_id = None
        try:
            socket.send(self.sdk.server_credentials())
        except Exception as error:
            print("Felrax WebSocket authentication:", error)
            socket.close()

    def _on_close(self, socket, status, message):
        with self.state_lock:
            if self.socket is socket:
                self.socket = None
                self.ready = False
                self.fetch_request_id = None
                if self.publish:
                    value = self.publish[1]
                    if value not in self.pending:
                        self.pending.appendleft(value)
                    self.publish = None
        self.sdk.connected(False, "WebSocket disconnected")

    def _on_error(self, socket, error):
        if self.active:
            print("Felrax WebSocket:", error)

    def _on_message(self, socket, message):
        if isinstance(message, str):
            if message == "ready":
                with self.state_lock:
                    if self.socket is not socket:
                        return
                    self.ready = True
                self.sdk.connected(True, "WebSocket ready")
                self._send_history_fetch(socket)
                self._send_next_publish(socket)
            else:
                print("Felrax WebSocket unexpected text:", message)
                socket.close()
            return

        try:
            frame = self.message_proto.RelayFrame.FromString(message)
            body = frame.WhichOneof("body")
            if body == "live" and frame.request_id == 0:
                self._deliver(frame.live.SerializeToString(), FELRAX_STREAM)
            elif body == "ack":
                self._handle_ack(socket, frame)
            elif body == "page":
                self._handle_page(socket, frame)
            elif body == "error":
                raise RuntimeError(frame.error)
            else:
                raise RuntimeError("unexpected Felrax WebSocket frame")
        except Exception as error:
            print("Felrax WebSocket frame:", error)
            socket.close()

    def _send_history_fetch(self, socket):
        with self.state_lock:
            if not self.ready or self.fetch_request_id is not None:
                return
            request_id = self._next_request_id()
            self.fetch_request_id = request_id
            cursor = self.cursor
        frame = self.message_proto.RelayFrame(request_id=request_id)
        frame.fetch.after_cursor = cursor
        frame.fetch.limit = 1000
        frame.fetch.max_bytes = 262144
        frame.fetch.skip_message_count = True
        if not self._send_frame(socket, frame):
            with self.state_lock:
                if self.fetch_request_id == request_id:
                    self.fetch_request_id = None

    def _send_next_publish(self, socket):
        with self.state_lock:
            if not self.ready or self.publish is not None or not self.pending:
                return
            request_id = self._next_request_id()
            value = self.pending.popleft()
            self.publish = (request_id, value)
        frame = self.message_proto.RelayFrame(request_id=request_id)
        frame.publish.ParseFromString(value)
        if not self._send_frame(socket, frame):
            with self.state_lock:
                if self.publish and self.publish[0] == request_id:
                    self.pending.appendleft(value)
                    self.publish = None

    def _handle_ack(self, socket, frame):
        with self.state_lock:
            if not self.publish or self.publish[0] != frame.request_id:
                raise RuntimeError("publish acknowledgment does not match an in-flight message")
            value = self.publish[1]
            envelope = self.message_proto.Envelope.FromString(value)
            if frame.ack.uid != envelope.transport_uid:
                raise RuntimeError("publish acknowledgment UID does not match")
            self.publish = None
        if not frame.ack.ok:
            print("Felrax server rejected an outbound envelope")
        self._send_next_publish(socket)

    def _handle_page(self, socket, frame):
        with self.state_lock:
            if self.fetch_request_id != frame.request_id:
                raise RuntimeError("history page does not match the outstanding request")
            self.fetch_request_id = None
            cursor_before_page = self.cursor

        page = frame.page
        if self.store_id is not None and page.store_id != self.store_id:
            self.store_id = page.store_id
            self.cursor = 0
            self._send_history_fetch(socket)
            return
        self.store_id = page.store_id
        for item in page.items:
            self.cursor = max(self.cursor, item.cursor)
            self._deliver(item.envelope.SerializeToString(), FELRAX_HISTORY)
        if page.has_more:
            if self.cursor == cursor_before_page:
                raise RuntimeError("history cursor did not advance")
            self._send_history_fetch(socket)
        else:
            self._send_next_publish(socket)

    def _deliver(self, value, source):
        with self.sent_lock:
            if value in self.sent:
                self.sent.remove(value)
                self.sent_order.remove(value)
                return
        self.sdk.deliver(value, source)

    def close(self):
        self.active = False
        with self.state_lock:
            socket = self.socket
            self.ready = False
        if socket:
            socket.close()
        self.sender_thread.join(timeout=2)
        self.connection_thread.join(timeout=2)


def websocket_endpoint(endpoint):
    parsed = urlsplit(endpoint.rstrip("/"))
    scheme = {"http": "ws", "https": "wss", "ws": "ws", "wss": "wss"}.get(parsed.scheme)
    if scheme is None:
        raise ValueError(f"unsupported Felrax server URL: {endpoint}")
    path = parsed.path if parsed.path.endswith("/v1/ws") else f"{parsed.path.rstrip('/')}/v1/ws"
    return urlunsplit((scheme, parsed.netloc, path, parsed.query, ""))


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
    message_proto = load_message_proto(root)
    sdk = Sdk(data_dir)
    transport = WebSocketTransport(sdk, os.environ.get("FELRAX_SERVER_URL", "https://public.felrax.app"), message_proto)
    window = webview.create_window("Felrax Python WebView", web.as_uri(), js_api=Bridge(sdk))
    try:
        webview.start()
    finally:
        transport.close()
        sdk.close()


if __name__ == "__main__":
    main()
