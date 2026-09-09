#pragma once
#include <stdbool.h>
#include <stdint.h>
#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef enum FelraxResult {
    FELRAX_OK = 0,
    FELRAX_NO_MSG = 1,
    FELRAX_ERR = -1,
    FELRAX_ERR_INVALID_ARGUMENT = -2,
    FELRAX_ERR_PANIC = -3,
    FELRAX_ERR_DECODE = -4
} FelraxResult;

uint32_t felrax_plugin_sdk_abi_version(void);
const char* felrax_plugin_last_error(void);

void felrax_free(uint8_t* ptr, size_t len);
int32_t felrax_envelope_group_id(
    const uint8_t* envelope,
    size_t envelope_len,
    uint8_t* out,
    size_t out_capacity,
    size_t* out_len
);

void* felrax_client_connect();

/* Versioned JSON plugin API. Requests and responses use UTF-8 JSON bytes. */
int32_t felrax_plugin_request(
    void* client,
    const uint8_t* in_ptr,
    size_t in_len,
    uint8_t** out_ptr,
    size_t* out_len
);

int32_t felrax_plugin_poll_event(
    void* client,
    uint8_t** out_ptr,
    size_t* out_len
);

int32_t felrax_plugin_wait_event(
    void* client,
    uint64_t timeout_ms,
    uint8_t** out_ptr,
    size_t* out_len
);

void felrax_client_close(void* client);

typedef struct DesktopRuntime FelraxRuntime;
typedef struct FelraxNativeUi FelraxNativeUi;
typedef enum FelraxGroupProtocol {
    FELRAX_GROUP_PROTOCOL_MLS = 0,
    FELRAX_GROUP_PROTOCOL_STATIC_GROUP_KEY = 1,
    FELRAX_GROUP_PROTOCOL_TRANSPORT_ONLY = 2
} FelraxGroupProtocol;
typedef struct FelraxBuffer {
    uint8_t* data;
    size_t len;
} FelraxBuffer;
#define FELRAX_SDK_ABI_VERSION 1

typedef enum FelraxTransportSource {
    FELRAX_TRANSPORT_STREAM = 0,
    FELRAX_TRANSPORT_HISTORY = 1,
    FELRAX_TRANSPORT_CACHE = 2,
    FELRAX_TRANSPORT_CONTROL = 3
} FelraxTransportSource;

FelraxRuntime* felrax_runtime_start(
    const char* data_dir,
    const char* ipc_namespace,
    bool gps
);

bool felrax_runtime_register_web_ui(
    FelraxRuntime* runtime,
    const char* web_ui_id,
    const char* capabilities_json
);

bool felrax_runtime_register_plugin(
    FelraxRuntime* runtime,
    const char* plugin_id,
    const char* capabilities_json
);

bool felrax_runtime_attach_host_transport(
    FelraxRuntime* runtime,
    const char* transport_id
);

FelraxRuntime* felrax_runtime_start_with_protocol(
    const char* data_dir,
    const char* ipc_namespace,
    bool gps,
    uint32_t protocol
);

FelraxRuntime* felrax_runtime_start_with_protocol_config(
    const char* data_dir,
    const char* ipc_namespace,
    bool gps,
    int32_t default_protocol,
    uint32_t protocols_mask
);

/* Attach the SDK's built-in REST transport. */
bool felrax_runtime_attach_rest_transport(
    FelraxRuntime* runtime,
    const char* endpoint
);

bool felrax_runtime_deliver_inbound(
    FelraxRuntime* runtime,
    const uint8_t* envelope,
    size_t envelope_len,
    uint32_t source
);

int32_t felrax_runtime_deliver_tak_cot(
    FelraxRuntime* runtime,
    const uint8_t* cot,
    size_t cot_len
);

bool felrax_runtime_report_replay_status(
    FelraxRuntime* runtime,
    bool active,
    uint64_t scanned,
    uint64_t total
);

void felrax_runtime_detach_host_transport(FelraxRuntime* runtime);

FelraxResult felrax_runtime_wait_outbound(
    FelraxRuntime* runtime,
    uint64_t timeout_ms,
    uint8_t** out_ptr,
    size_t* out_len
);

bool felrax_runtime_set_transport_connected(
    FelraxRuntime* runtime,
    bool connected,
    const char* detail
);

uint32_t felrax_sdk_abi_version(void);

FelraxBuffer felrax_runtime_request(
    FelraxRuntime* runtime,
    const uint8_t* request,
    size_t request_len
);

FelraxBuffer felrax_runtime_wait_event(
    FelraxRuntime* runtime,
    uint64_t session_id,
    uint64_t timeout_ms
);

/* Host power/resource snapshot as UTF-8 JSON. Free with felrax_buffer_free. */
FelraxBuffer felrax_runtime_power_snapshot(FelraxRuntime* runtime);

void felrax_buffer_free(FelraxBuffer buffer);
const char* felrax_runtime_last_error(void);
void felrax_runtime_stop(FelraxRuntime* runtime);

uint32_t felrax_native_ui_abi_version(void);
FelraxNativeUi* felrax_native_ui_create(
    FelraxRuntime* runtime,
    const void* egui_context,
    const void* render_state,
    float top_inset
);
bool felrax_native_ui_render(FelraxNativeUi* native_ui, void* egui_ui);
void felrax_native_ui_destroy(FelraxNativeUi* native_ui);

#ifdef __cplusplus
}
#endif
