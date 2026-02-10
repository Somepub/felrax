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

void* felrax_client_connect(const uint8_t* endpoint, size_t endpoint_len);

int32_t felrax_client_send(
    void* client,
    const uint8_t* in_ptr,
    size_t in_len,
    uint8_t** out_ptr,
    size_t* out_len
);

int32_t felrax_client_poll_event(
    void* client,
    uint8_t** out_ptr,
    size_t* out_len
);

void felrax_client_close(void* client);

#ifdef __cplusplus
}
#endif
