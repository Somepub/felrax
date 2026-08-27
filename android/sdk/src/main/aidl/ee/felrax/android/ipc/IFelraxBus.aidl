package ee.felrax.android.ipc;

import ee.felrax.android.ipc.IFelraxPluginEventCallback;

interface IFelraxBus {
    boolean registerTrustedWebUi(long busHandle, String pluginId);
    byte[] sendPluginRequest(long busHandle, in byte[] request);
    byte[] pollPluginEvent(long busHandle, long sessionId);
    byte[] waitPluginEvent(long busHandle, long sessionId, long timeoutMillis);
    void subscribePluginEvents(long busHandle, long sessionId, IFelraxPluginEventCallback callback);
    void unsubscribePluginEvents(IFelraxPluginEventCallback callback);
}
