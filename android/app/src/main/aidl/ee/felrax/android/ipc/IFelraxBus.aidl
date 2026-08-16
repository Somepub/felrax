package ee.felrax.android.ipc;

interface IFelraxBus {
    byte[] sendPluginRequest(long busHandle, in byte[] request);
    byte[] pollPluginEvent(long busHandle, long sessionId);
}
