#pragma once
#include <stdint.h>
#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef enum FelraxResult {
    FELRAX_OK = 0,
    FELRAX_NO_MSG = 1,
    FELRAX_ERR = -1
} FelraxResult;

void felrax_free(uint8_t* ptr, size_t len);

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

#ifdef __cplusplus
}
#endif
