#include <napi/native_api.h>
#include <hilog/log.h>
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#undef LOG_DOMAIN
#undef LOG_TAG
#define LOG_DOMAIN 0x3200
#define LOG_TAG "BiliFMNative"

extern int32_t bilifm_ohos_start_server(const char* db_path, char* err_buf, size_t err_buf_len);
extern int32_t bilifm_ohos_get_port(void);
extern void bilifm_ohos_stop_server(void);

static napi_value JsStartServer(napi_env env, napi_callback_info info) {
    size_t argc = 1;
    napi_value args[1] = { NULL };
    napi_status st = napi_get_cb_info(env, info, &argc, args, NULL, NULL);
    if (st != napi_ok || argc < 1) {
        napi_throw_type_error(env, NULL, "startServer expects 1 string argument (dbPath)");
        return NULL;
    }

    size_t str_len = 0;
    st = napi_get_value_string_utf8(env, args[0], NULL, 0, &str_len);
    if (st != napi_ok) {
        napi_throw_type_error(env, NULL, "dbPath must be a string");
        return NULL;
    }

    char* path_buf = (char*)malloc(str_len + 1);
    if (!path_buf) {
        napi_throw_error(env, NULL, "Out of memory");
        return NULL;
    }

    size_t copied = 0;
    st = napi_get_value_string_utf8(env, args[0], path_buf, str_len + 1, &copied);
    if (st != napi_ok) {
        free(path_buf);
        napi_throw_error(env, NULL, "Failed to read dbPath string");
        return NULL;
    }
    path_buf[copied] = '\0';

    char err_buf[512];
    err_buf[0] = '\0';
    int32_t port = bilifm_ohos_start_server(path_buf, err_buf, sizeof(err_buf));
    free(path_buf);

    if (port <= 0) {
        const char* msg = err_buf[0] ? err_buf : "Failed to start BiliFM server";
        OH_LOG_ERROR(LOG_APP, "startServer failed: %{public}s", msg);
        napi_throw_error(env, NULL, msg);
        return NULL;
    }

    OH_LOG_INFO(LOG_APP, "BiliFM embedded server listening on port %{public}d", port);

    napi_value result = NULL;
    napi_create_int32(env, port, &result);
    return result;
}

static napi_value JsGetPort(napi_env env, napi_callback_info info) {
    (void)info;
    int32_t port = bilifm_ohos_get_port();
    napi_value result = NULL;
    napi_create_int32(env, port, &result);
    return result;
}

static napi_value JsStopServer(napi_env env, napi_callback_info info) {
    (void)info;
    bilifm_ohos_stop_server();
    napi_value undef = NULL;
    napi_get_undefined(env, &undef);
    return undef;
}

static napi_value Init(napi_env env, napi_value exports) {
    napi_property_descriptor desc[] = {
        { "startServer", NULL, JsStartServer, NULL, NULL, NULL, napi_default, NULL },
        { "getPort",     NULL, JsGetPort,     NULL, NULL, NULL, napi_default, NULL },
        { "stopServer",  NULL, JsStopServer,  NULL, NULL, NULL, napi_default, NULL },
    };
    napi_define_properties(env, exports, sizeof(desc) / sizeof(desc[0]), desc);
    return exports;
}

static napi_module bilifm_module = {
    .nm_version = 1,
    .nm_flags = 0,
    .nm_filename = NULL,
    .nm_register_func = Init,
    .nm_modname = "bilifm_ohos",
    .nm_priv = NULL,
    .reserved = { 0 },
};

__attribute__((constructor)) static void RegisterBilifmOhosModule(void) {
    napi_module_register(&bilifm_module);
}
