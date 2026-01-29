package ee.felrax.android.ipc;

interface IFelraxBusListener {
    void onEvent(in byte[] envelope);
}
