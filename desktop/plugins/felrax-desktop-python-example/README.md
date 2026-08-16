# Python Plugin API example

`main.py` connects through the desktop SDK JSON Plugin API, authenticates with the
launch token, subscribes to Group and map-object snapshots, and prints subsequent
events. It does not generate protobuf bindings or access the transport bus directly.

The plugin manifest must grant `groups.read` and `map.objects.read`.
