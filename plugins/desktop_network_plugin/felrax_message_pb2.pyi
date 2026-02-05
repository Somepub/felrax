import datetime

from google.protobuf import timestamp_pb2 as _timestamp_pb2
from google.protobuf.internal import enum_type_wrapper as _enum_type_wrapper
from google.protobuf import descriptor as _descriptor
from google.protobuf import message as _message
from collections.abc import Mapping as _Mapping
from typing import ClassVar as _ClassVar, Optional as _Optional, Union as _Union

DESCRIPTOR: _descriptor.FileDescriptor

class Version(int, metaclass=_enum_type_wrapper.EnumTypeWrapper):
    __slots__ = ()
    VERSION_UNSPECIFIED: _ClassVar[Version]
    VERSION_1: _ClassVar[Version]
VERSION_UNSPECIFIED: Version
VERSION_1: Version

class Envelope(_message.Message):
    __slots__ = ()
    VERSION_FIELD_NUMBER: _ClassVar[int]
    UID_FIELD_NUMBER: _ClassVar[int]
    TS_FIELD_NUMBER: _ClassVar[int]
    SENDER_UID_FIELD_NUMBER: _ClassVar[int]
    COMMAND_FIELD_NUMBER: _ClassVar[int]
    EVENT_FIELD_NUMBER: _ClassVar[int]
    ACK_FIELD_NUMBER: _ClassVar[int]
    version: Version
    uid: str
    ts: _timestamp_pb2.Timestamp
    sender_uid: str
    command: Command
    event: Event
    ack: Ack
    def __init__(self, version: _Optional[_Union[Version, str]] = ..., uid: _Optional[str] = ..., ts: _Optional[_Union[datetime.datetime, _timestamp_pb2.Timestamp, _Mapping]] = ..., sender_uid: _Optional[str] = ..., command: _Optional[_Union[Command, _Mapping]] = ..., event: _Optional[_Union[Event, _Mapping]] = ..., ack: _Optional[_Union[Ack, _Mapping]] = ...) -> None: ...

class Ack(_message.Message):
    __slots__ = ()
    UID_FIELD_NUMBER: _ClassVar[int]
    OK_FIELD_NUMBER: _ClassVar[int]
    uid: str
    ok: bool
    def __init__(self, uid: _Optional[str] = ..., ok: _Optional[bool] = ...) -> None: ...

class Command(_message.Message):
    __slots__ = ()
    ADD_FEATURE_FIELD_NUMBER: _ClassVar[int]
    REMOVE_FEATURE_FIELD_NUMBER: _ClassVar[int]
    add_feature: AddFeature
    remove_feature: RemoveFeature
    def __init__(self, add_feature: _Optional[_Union[AddFeature, _Mapping]] = ..., remove_feature: _Optional[_Union[RemoveFeature, _Mapping]] = ...) -> None: ...

class Event(_message.Message):
    __slots__ = ()
    FEATURE_ADDED_FIELD_NUMBER: _ClassVar[int]
    FEATURE_REMOVED_FIELD_NUMBER: _ClassVar[int]
    feature_added: FeatureAdded
    feature_removed: FeatureRemoved
    def __init__(self, feature_added: _Optional[_Union[FeatureAdded, _Mapping]] = ..., feature_removed: _Optional[_Union[FeatureRemoved, _Mapping]] = ...) -> None: ...

class AddFeature(_message.Message):
    __slots__ = ()
    FEATURE_FIELD_NUMBER: _ClassVar[int]
    feature: Feature
    def __init__(self, feature: _Optional[_Union[Feature, _Mapping]] = ...) -> None: ...

class RemoveFeature(_message.Message):
    __slots__ = ()
    UID_FIELD_NUMBER: _ClassVar[int]
    uid: str
    def __init__(self, uid: _Optional[str] = ...) -> None: ...

class FeatureAdded(_message.Message):
    __slots__ = ()
    FEATURE_FIELD_NUMBER: _ClassVar[int]
    feature: Feature
    def __init__(self, feature: _Optional[_Union[Feature, _Mapping]] = ...) -> None: ...

class FeatureRemoved(_message.Message):
    __slots__ = ()
    UID_FIELD_NUMBER: _ClassVar[int]
    uid: str
    def __init__(self, uid: _Optional[str] = ...) -> None: ...

class Feature(_message.Message):
    __slots__ = ()
    UID_FIELD_NUMBER: _ClassVar[int]
    STYLE_FIELD_NUMBER: _ClassVar[int]
    POS_FIELD_NUMBER: _ClassVar[int]
    DOT_FIELD_NUMBER: _ClassVar[int]
    RECTANGLE_FIELD_NUMBER: _ClassVar[int]
    CIRCLE_FIELD_NUMBER: _ClassVar[int]
    TEXT_FIELD_NUMBER: _ClassVar[int]
    PLI_FIELD_NUMBER: _ClassVar[int]
    uid: str
    style: Style
    pos: Point
    dot: Dot
    rectangle: Rectangle
    circle: Circle
    text: Text
    pli: Pli
    def __init__(self, uid: _Optional[str] = ..., style: _Optional[_Union[Style, _Mapping]] = ..., pos: _Optional[_Union[Point, _Mapping]] = ..., dot: _Optional[_Union[Dot, _Mapping]] = ..., rectangle: _Optional[_Union[Rectangle, _Mapping]] = ..., circle: _Optional[_Union[Circle, _Mapping]] = ..., text: _Optional[_Union[Text, _Mapping]] = ..., pli: _Optional[_Union[Pli, _Mapping]] = ...) -> None: ...

class Rgba(_message.Message):
    __slots__ = ()
    R_FIELD_NUMBER: _ClassVar[int]
    G_FIELD_NUMBER: _ClassVar[int]
    B_FIELD_NUMBER: _ClassVar[int]
    A_FIELD_NUMBER: _ClassVar[int]
    r: int
    g: int
    b: int
    a: int
    def __init__(self, r: _Optional[int] = ..., g: _Optional[int] = ..., b: _Optional[int] = ..., a: _Optional[int] = ...) -> None: ...

class Style(_message.Message):
    __slots__ = ()
    RGBA_FIELD_NUMBER: _ClassVar[int]
    STROKE_FIELD_NUMBER: _ClassVar[int]
    SIZE_FIELD_NUMBER: _ClassVar[int]
    FILL_FIELD_NUMBER: _ClassVar[int]
    FILL_RGBA_FIELD_NUMBER: _ClassVar[int]
    rgba: Rgba
    stroke: float
    size: float
    fill: bool
    fill_rgba: Rgba
    def __init__(self, rgba: _Optional[_Union[Rgba, _Mapping]] = ..., stroke: _Optional[float] = ..., size: _Optional[float] = ..., fill: _Optional[bool] = ..., fill_rgba: _Optional[_Union[Rgba, _Mapping]] = ...) -> None: ...

class Point(_message.Message):
    __slots__ = ()
    LAT_FIELD_NUMBER: _ClassVar[int]
    LON_FIELD_NUMBER: _ClassVar[int]
    lat: float
    lon: float
    def __init__(self, lat: _Optional[float] = ..., lon: _Optional[float] = ...) -> None: ...

class Dot(_message.Message):
    __slots__ = ()
    def __init__(self) -> None: ...

class Rectangle(_message.Message):
    __slots__ = ()
    WIDTH_M_FIELD_NUMBER: _ClassVar[int]
    HEIGHT_M_FIELD_NUMBER: _ClassVar[int]
    width_m: float
    height_m: float
    def __init__(self, width_m: _Optional[float] = ..., height_m: _Optional[float] = ...) -> None: ...

class Circle(_message.Message):
    __slots__ = ()
    RADIUS_M_FIELD_NUMBER: _ClassVar[int]
    radius_m: float
    def __init__(self, radius_m: _Optional[float] = ...) -> None: ...

class Text(_message.Message):
    __slots__ = ()
    VALUE_FIELD_NUMBER: _ClassVar[int]
    value: str
    def __init__(self, value: _Optional[str] = ...) -> None: ...

class Pli(_message.Message):
    __slots__ = ()
    UID_FIELD_NUMBER: _ClassVar[int]
    CALLSIGN_FIELD_NUMBER: _ClassVar[int]
    uid: str
    callsign: str
    def __init__(self, uid: _Optional[str] = ..., callsign: _Optional[str] = ...) -> None: ...
