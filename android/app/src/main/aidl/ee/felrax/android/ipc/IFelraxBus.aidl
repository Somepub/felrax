package ee.felrax.android.ipc;

interface IFelraxBus {
    byte[] sendPluginRequest(long busHandle, in byte[] request);
    byte[] pollPluginEvent(long busHandle, long sessionId);
    byte[] waitPluginEvent(long busHandle, long sessionId, long timeoutMillis);
}
