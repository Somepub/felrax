package ee.felrax.android.ipc;

import ee.felrax.android.ipc.IFelraxBusListener;

interface IFelraxBus {
    byte[] sendMessage(long busHandle, in byte[] envelope);
    void registerListener(long busHandle, IFelraxBusListener listener);
    void unregisterListener(long busHandle, IFelraxBusListener listener);
}
