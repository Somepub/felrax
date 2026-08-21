package ee.felrax.android.ipc;

oneway interface IFelraxPluginEventCallback {
    void onPluginEvent(in byte[] event);
}
