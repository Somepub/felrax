#ifndef FELRAX_RUNTIME_H
#define FELRAX_RUNTIME_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct DesktopRuntime FelraxRuntime;
typedef struct FelraxBuffer {
    uint8_t *data;
    size_t len;
} FelraxBuffer;

FelraxRuntime *felrax_runtime_start(
    const char *data_dir,
    const char *ipc_namespace,
    bool gps
);
bool felrax_runtime_register_javascript_plugin(
    FelraxRuntime *runtime,
    const char *plugin_id,
    const char *capabilities_json
);
FelraxBuffer felrax_runtime_request(
    FelraxRuntime *runtime,
    const uint8_t *request,
    size_t request_len
);
FelraxBuffer felrax_runtime_wait_event(
    FelraxRuntime *runtime,
    uint64_t session_id,
    uint64_t timeout_ms
);
void felrax_buffer_free(FelraxBuffer buffer);
const char *felrax_runtime_last_error(void);
void felrax_runtime_stop(FelraxRuntime *runtime);

#ifdef __cplusplus
}
#endif

#endif
