package app.felrax.ipc;

oneway interface IFelraxPluginEventCallback {
    void onPluginEvent(in byte[] event);
}
