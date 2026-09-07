#pragma once
#include <stddef.h>
#include <stdint.h>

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
void* felrax_client_connect(void);
int32_t felrax_plugin_request(
    void* client,
    const uint8_t* in_ptr,
    size_t in_len,
    uint8_t** out_ptr,
    size_t* out_len
);
int32_t felrax_plugin_poll_event(void* client, uint8_t** out_ptr, size_t* out_len);
int32_t felrax_plugin_wait_event(
    void* client,
    uint64_t timeout_ms,
    uint8_t** out_ptr,
    size_t* out_len
);
int32_t felrax_envelope_group_id(
    const uint8_t* envelope,
    size_t envelope_len,
    uint8_t* out,
    size_t out_capacity,
    size_t* out_len
);
const char* felrax_plugin_last_error(void);
void felrax_client_close(void* client);
void felrax_free(uint8_t* ptr, size_t len);

#ifdef __cplusplus
}
#endif
