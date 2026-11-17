package app.felrax.ipc;

import app.felrax.ipc.IFelraxRuntimeEventCallback;
import android.os.IBinder;

interface IFelraxRuntime {
    int protocolVersion();
    boolean isReady();
    void attachUi(IBinder token);
    void detachUi(IBinder token);
    void setUiVisible(IBinder token, boolean visible);
    boolean registerTrustedWebUi(String pluginId);
    byte[] sendRequest(long busHandle, in byte[] request);
    void pluginDisconnected(String pluginId);
    void subscribeEvents(long busHandle, long sessionId, IFelraxRuntimeEventCallback callback);
    void unsubscribeEvents(long busHandle, long sessionId, IFelraxRuntimeEventCallback callback);
}
