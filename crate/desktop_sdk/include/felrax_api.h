#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef _WIN32
  #define FELRAX_API __declspec(dllimport)
#else
  #define FELRAX_API
#endif

typedef struct {
    uint8_t* ptr;
    size_t len;
} FelraxBuf;

typedef struct {
    void* ptr;
} FelraxClientHandle;

FELRAX_API FelraxClientHandle felrax_client_connect_default(void);
FELRAX_API FelraxClientHandle felrax_client_connect(const char* endpoint);
FELRAX_API void felrax_client_close(FelraxClientHandle h);

FELRAX_API bool felrax_client_send(
    FelraxClientHandle h,
    const uint8_t* in_ptr,
    size_t in_len,
    FelraxBuf* out_ack
);

FELRAX_API bool felrax_client_poll_event(
    FelraxClientHandle h,
    FelraxBuf* out_env
);

FELRAX_API void felrax_buf_free(FelraxBuf buf);
