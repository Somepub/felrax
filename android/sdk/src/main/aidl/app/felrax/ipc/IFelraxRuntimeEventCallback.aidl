package app.felrax.ipc;

interface IFelraxRuntimeEventCallback {
    void onRuntimeEvent(long sessionId, in byte[] event);
}
