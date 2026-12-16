# Rust loads ImeView by name and registers its native methods at runtime.
-keep,allowoptimization class ee.felrax.rust.ime.glue.ImeView { *; }
