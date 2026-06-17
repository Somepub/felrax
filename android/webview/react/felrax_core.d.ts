declare namespace wasm_bindgen {
    /* tslint:disable */
    /* eslint-disable */

    export class WasmBus {
        free(): void;
        [Symbol.dispose](): void;
        get_device_json(): string;
        constructor();
        on_outgoing(cb: Function): void;
        on_redraw(cb: Function): void;
        poll(): void;
        push_envelope(bytes: Uint8Array): void;
        send_command(bytes: Uint8Array): void;
        set_device(json: string): void;
        update_gps(lat: number, lon: number, heading: number): void;
    }

    export class WasmDevice {
        free(): void;
        [Symbol.dispose](): void;
        active_send_groups(): string;
        add_group(name: string): void;
        static from_json(json: string): WasmDevice;
        group_names(): string;
        is_in_group(group_id: number): boolean;
        location_source(): string;
        constructor();
        remove_group(name: string): void;
        reporting_interval_ms(): number;
        reporting_rate(): string;
        set_location_source(idx: number): void;
        set_reporting_rate(idx: number): void;
        to_json(): string;
        callsign: string;
        location_enabled: boolean;
        manual_interval_seconds: number;
        readonly uid: string;
    }

    export class WasmGps {
        free(): void;
        [Symbol.dispose](): void;
        apply_settings(enabled: boolean, interval_ms: bigint): void;
        constructor();
        on_location(cb: Function): void;
        push_location(latitude: number, longitude: number, accuracy: number, altitude: number | null | undefined, speed: number | null | undefined, heading_deg: number | null | undefined, timestamp: number): void;
        start(): void;
        stop(): void;
    }

    export function init_vt_worker(): void;

    export function process_message(msg: any): any;

    export function start_map(canvas: HTMLCanvasElement): Promise<void>;

}
declare type InitInput = RequestInfo | URL | Response | BufferSource | WebAssembly.Module;

declare interface InitOutput {
    readonly memory: WebAssembly.Memory;
    readonly __wbg_wasmgps_free: (a: number, b: number) => void;
    readonly wasmgps_apply_settings: (a: number, b: number, c: bigint) => void;
    readonly wasmgps_new: () => number;
    readonly wasmgps_on_location: (a: number, b: any) => void;
    readonly wasmgps_push_location: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number, i: number, j: number, k: number) => void;
    readonly wasmgps_start: (a: number) => [number, number];
    readonly wasmgps_stop: (a: number) => void;
    readonly start_map: (a: any) => any;
    readonly __wbg_wasmbus_free: (a: number, b: number) => void;
    readonly wasmbus_get_device_json: (a: number) => [number, number];
    readonly wasmbus_new: () => number;
    readonly wasmbus_on_outgoing: (a: number, b: any) => void;
    readonly wasmbus_on_redraw: (a: number, b: any) => void;
    readonly wasmbus_poll: (a: number) => void;
    readonly wasmbus_push_envelope: (a: number, b: number, c: number) => void;
    readonly wasmbus_send_command: (a: number, b: number, c: number) => void;
    readonly wasmbus_set_device: (a: number, b: number, c: number) => [number, number];
    readonly wasmbus_update_gps: (a: number, b: number, c: number, d: number) => void;
    readonly __wbg_wasmdevice_free: (a: number, b: number) => void;
    readonly wasmdevice_active_send_groups: (a: number) => [number, number];
    readonly wasmdevice_add_group: (a: number, b: number, c: number) => void;
    readonly wasmdevice_callsign: (a: number) => [number, number];
    readonly wasmdevice_from_json: (a: number, b: number) => [number, number, number];
    readonly wasmdevice_group_names: (a: number) => [number, number];
    readonly wasmdevice_is_in_group: (a: number, b: number) => number;
    readonly wasmdevice_location_enabled: (a: number) => number;
    readonly wasmdevice_location_source: (a: number) => [number, number];
    readonly wasmdevice_manual_interval_seconds: (a: number) => number;
    readonly wasmdevice_new: () => number;
    readonly wasmdevice_remove_group: (a: number, b: number, c: number) => void;
    readonly wasmdevice_reporting_interval_ms: (a: number) => number;
    readonly wasmdevice_reporting_rate: (a: number) => [number, number];
    readonly wasmdevice_set_callsign: (a: number, b: number, c: number) => void;
    readonly wasmdevice_set_location_enabled: (a: number, b: number) => void;
    readonly wasmdevice_set_location_source: (a: number, b: number) => void;
    readonly wasmdevice_set_manual_interval_seconds: (a: number, b: number) => void;
    readonly wasmdevice_set_reporting_rate: (a: number, b: number) => void;
    readonly wasmdevice_to_json: (a: number) => [number, number];
    readonly wasmdevice_uid: (a: number) => [number, number];
    readonly init_vt_worker: () => void;
    readonly process_message: (a: any) => any;
    readonly wasm_bindgen__closure__destroy__h4276f105cced2ba5: (a: number, b: number) => void;
    readonly wasm_bindgen__closure__destroy__hd1ecc0c104988b7b: (a: number, b: number) => void;
    readonly wasm_bindgen__closure__destroy__h0c9b3f0f3d6124a6: (a: number, b: number) => void;
    readonly wasm_bindgen__closure__destroy__h0f098e3ea6563c2c: (a: number, b: number) => void;
    readonly wasm_bindgen__closure__destroy__h863a8d57e3b34d7c: (a: number, b: number) => void;
    readonly wasm_bindgen__closure__destroy__h941b159f1e46a95f: (a: number, b: number) => void;
    readonly wasm_bindgen__closure__destroy__h00a7dc8e26a4ad1c: (a: number, b: number) => void;
    readonly wasm_bindgen__closure__destroy__hd49eb85c10da4eb7: (a: number, b: number) => void;
    readonly wasm_bindgen__closure__destroy__hae74dc5077c08a38: (a: number, b: number) => void;
    readonly wasm_bindgen__closure__destroy__h5f3c7456a5bfbc4a: (a: number, b: number) => void;
    readonly wasm_bindgen__closure__destroy__hfd5544b9c922803c: (a: number, b: number) => void;
    readonly wasm_bindgen__closure__destroy__hf9aa4e89efb3d786: (a: number, b: number) => void;
    readonly wasm_bindgen__closure__destroy__hd7498ad10820ea07: (a: number, b: number) => void;
    readonly wasm_bindgen__convert__closures_____invoke__h47b171d6649043c7: (a: number, b: number, c: any) => [number, number];
    readonly wasm_bindgen__convert__closures_____invoke__hcc9b6708b43684ae: (a: number, b: number, c: any, d: any) => void;
    readonly wasm_bindgen__convert__closures_____invoke__h1f0bd1fd5b872e33: (a: number, b: number, c: any, d: any) => void;
    readonly wasm_bindgen__convert__closures_____invoke__h35ee6f12b95181c9: (a: number, b: number, c: any) => void;
    readonly wasm_bindgen__convert__closures_____invoke__h975eed30f84d7988: (a: number, b: number, c: any) => void;
    readonly wasm_bindgen__convert__closures_____invoke__h2178148ceb7df0a8: (a: number, b: number, c: any) => void;
    readonly wasm_bindgen__convert__closures_____invoke__h658da5a98802bf4b: (a: number, b: number, c: any) => void;
    readonly wasm_bindgen__convert__closures_____invoke__h85226fe0deff2f83: (a: number, b: number, c: any) => void;
    readonly wasm_bindgen__convert__closures_____invoke__he3e10054b4a662ee: (a: number, b: number, c: any) => void;
    readonly wasm_bindgen__convert__closures_____invoke__hfa66cec05b097af6: (a: number, b: number, c: any) => void;
    readonly wasm_bindgen__convert__closures_____invoke__hbb3d34dafcd0cf1b: (a: number, b: number, c: any) => void;
    readonly wasm_bindgen__convert__closures_____invoke__h037dbeaa45843ef7: (a: number, b: number, c: any) => void;
    readonly wasm_bindgen__convert__closures_____invoke__h11fbc051e9ea2f3b: (a: number, b: number, c: any) => void;
    readonly wasm_bindgen__convert__closures_____invoke__h8b5e0efba2f33d1c: (a: number, b: number) => number;
    readonly wasm_bindgen__convert__closures_____invoke__h81eabef4608ca895: (a: number, b: number) => void;
    readonly __wbindgen_malloc: (a: number, b: number) => number;
    readonly __wbindgen_realloc: (a: number, b: number, c: number, d: number) => number;
    readonly __externref_table_alloc: () => number;
    readonly __wbindgen_externrefs: WebAssembly.Table;
    readonly __wbindgen_exn_store: (a: number) => void;
    readonly __wbindgen_free: (a: number, b: number, c: number) => void;
    readonly __externref_table_dealloc: (a: number) => void;
    readonly __wbindgen_start: () => void;
}

/**
 * If `module_or_path` is {RequestInfo} or {URL}, makes a request and
 * for everything else, calls `WebAssembly.instantiate` directly.
 *
 * @param {{ module_or_path: InitInput | Promise<InitInput> }} module_or_path - Passing `InitInput` directly is deprecated.
 *
 * @returns {Promise<InitOutput>}
 */
declare function wasm_bindgen (module_or_path?: { module_or_path: InitInput | Promise<InitInput> } | InitInput | Promise<InitInput>): Promise<InitOutput>;
