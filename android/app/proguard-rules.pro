# Rust calls these classes and members through JNI. Preserve their names and
# signatures while allowing R8 to optimize their implementations.
-keep,allowoptimization class app.felrax.FelraxActivity {
    native <methods>;
    void recoverNativeRecreation();
    void markNativeUiReady();
    boolean hasQrCamera();
    void startQrScan();
    void openEncfxFile();
    void openTakFile();
    void saveEncfxFile(java.lang.String,java.lang.String);
    java.lang.String pollQrScanResult();
    java.lang.String pollEncfxImportResult();
    java.lang.String pollTakFileSelectionResult();
    java.lang.String pollEncfxExportResult();
}
-keep,allowoptimization class app.felrax.FelraxMapView { native <methods>; }
-keep,allowoptimization class ee.felrax.runtime.FelraxNative { native <methods>; }
-keep,allowoptimization class ee.felrax.runtime.LocationProvider {
    native <methods>;
    *** startFromContext(...);
    *** stop(...);
    *** configure(...);
    *** selectProvider(...);
}

# These classes are loaded by name and their methods are called from Rust.
-keep,allowoptimization class app.felrax.CameraCapture { *; }
-keep,allowoptimization class app.felrax.CameraSender { *; }
-keep,allowoptimization class app.felrax.HardwareDecoder { *; }
-keep,allowoptimization class app.felrax.FelraxImageCapture { *; }
-keep,allowoptimization class app.felrax.FelraxLocalTilePicker { *; }
-keep,allowoptimization class ee.felrax.runtime.ProfileProtection { *; }
-keep,allowoptimization class ee.felrax.runtime.PluginDiscovery { *; }
-keep,allowoptimization class ee.felrax.runtime.DiscoveredPlugin { *; }
