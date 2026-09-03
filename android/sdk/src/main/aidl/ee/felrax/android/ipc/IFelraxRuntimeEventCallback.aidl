package ee.felrax.android.ipc;

interface IFelraxRuntimeEventCallback {
    void onRuntimeEvent(long sessionId, in byte[] event);
}
