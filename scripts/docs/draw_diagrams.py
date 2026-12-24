#!/usr/bin/env python3
"""Draw the guide's small, fixed-layout SVG maps and message sequences.

Each figure explains one flow. Teal is the main path, amber is control/recovery,
and purple is local state. Labels stay at a readable size; there is no zoom UI.
"""
from __future__ import annotations

from dataclasses import dataclass
from html import escape
from pathlib import Path
import textwrap

ROOT = Path(__file__).resolve().parents[2]

STYLE = """
svg { --fig:#fff; --soft:#eef1ed; --ink:#18201c; --muted:#5b6862;
      --line:#c3cbc5; --main:#0d776f; --control:#a85a08; --state:#6243bd;
      font-family:'IBM Plex Sans',system-ui,-apple-system,'Segoe UI',sans-serif; }
.boundary { fill:none; stroke:var(--line); stroke-width:1.4; stroke-dasharray:6 5; }
.boundary-title { font-size:17px; font-weight:600; fill:var(--ink); }
.node { fill:var(--fig); stroke:var(--ink); stroke-width:1.2; }
.title { fill:var(--ink); font-size:17px; font-weight:600; }
.sub { fill:var(--muted); font-size:14px; }
.edge { fill:none; stroke-width:2; }
.main { stroke:var(--main); } .control { stroke:var(--control); } .state { stroke:var(--state); }
.arrow-main { fill:var(--main); } .arrow-control { fill:var(--control); } .arrow-state { fill:var(--state); }
.label { font-size:14px; paint-order:stroke; stroke:var(--fig); stroke-width:6px; stroke-linejoin:round; }
.label-main { fill:var(--main); } .label-control { fill:var(--control); } .label-state { fill:var(--state); }
.life { stroke:var(--line); stroke-width:1.2; stroke-dasharray:4 5; }
"""


class Canvas:
    """Small drawing primitives shared by maps and sequences."""

    def __init__(self, name: str, title: str, height: int):
        self.name, self.title, self.height = name, title, height
        self.parts: list[str] = []

    def text(self, x: float, y: float, text: str, css: str, anchor: str = 'middle') -> None:
        self.parts.append(f'<text x="{x}" y="{y}" class="{css}" text-anchor="{anchor}">{escape(text)}</text>')

    def boundary(self, x: int, y: int, w: int, h: int, label: str) -> None:
        self.parts.append(f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="9" class="boundary"/>')
        self.text(x + 16, y + 28, label, 'boundary-title', 'start')

    def node(self, x: int, y: int, w: int, title: str, sub: str, h: int = 76) -> None:
        self.parts.append(f'<g><rect x="{x}" y="{y}" width="{w}" height="{h}" rx="6" class="node"/>')
        title_lines = title.split('\n')
        for i, line in enumerate(title_lines):
            self.text(x + w / 2, y + 27 + i * 20, line, 'title')
        for i, line in enumerate(sub.split('\n')):
            self.text(x + w / 2, y + 29 + len(title_lines) * 20 + i * 18, line, 'sub')
        self.parts.append('</g>')

    def arrow(self, points: list[tuple[float, float]], label: str = '',
              at: tuple[float, float] | None = None, tone: str = 'main',
              dashed: bool = False, both: bool = False) -> None:
        path = 'M' + ' L'.join(f'{x},{y}' for x, y in points)
        dash = ' stroke-dasharray="6 5"' if dashed else ''
        start = f' marker-start="url(#{self.name}-{tone})"' if both else ''
        self.parts.append(f'<path d="{path}" class="edge {tone}" marker-end="url(#{self.name}-{tone})"{start}{dash}/>')
        if label:
            assert at is not None
            for i, line in enumerate(label.split('\n')):
                self.text(at[0], at[1] + i * 18, line, f'label label-{tone}')

    def svg(self) -> str:
        markers = ''.join(f'<marker id="{self.name}-{tone}" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse"><path d="M0,0 L10,5 L0,10 z" class="arrow-{tone}"/></marker>' for tone in ('main', 'control', 'state'))
        return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 900 {self.height}" role="img" aria-labelledby="{self.name}-title">'
                f'<title id="{self.name}-title">{escape(self.title)}</title><style>{STYLE}</style><defs>{markers}</defs>'
                + f'<rect width="900" height="{self.height}" fill="#fff"/>'
                + ''.join(self.parts) + '</svg>\n')


@dataclass(frozen=True)
class Diagram:
    """A source diagram and the caption used by Markdown and the HTML reader."""

    name: str
    title: str
    caption: str
    kind: str
    svg: str


def grid(name: str, title: str, caption: str, columns: list[str],
         rows: list[list[tuple[str, str]]], labels: list[list[str]],
         tones: list[str] | None = None, reverse_rows: tuple[int, ...] = ()) -> Diagram:
    """Draw separate left-to-right paths, with clear column ownership."""
    height = 40 + len(rows) * 155
    c = Canvas(name, title, height)
    for i, column in enumerate(columns):
        c.boundary(18 + i * 300, 18, 264, height - 36, column)
    for r, row in enumerate(rows):
        y = 83 + r * 155
        tone = tones[r] if tones else 'main'
        for i, (node_title, sub) in enumerate(row):
            c.node(34 + i * 300, y, 232, node_title, sub)
        for i, label in enumerate(labels[r]):
            points = [(266 + i * 300, y + 38), (334 + i * 300, y + 38)]
            c.arrow(points[::-1] if r in reverse_rows else points,
                    label, (300 + i * 300, y + 5), tone)
    return Diagram(name, title, caption, 'flow', c.svg())


def sequence(name: str, title: str, caption: str, actors: list[tuple[str, str]],
             steps: list[tuple[int, int, str, str]]) -> Diagram:
    """Draw a short time sequence; self messages are local processing steps."""
    height = 122 + len(steps) * 80
    c = Canvas(name, title, height)
    spacing = 900 / len(actors)
    positions = [spacing * (i + .5) for i in range(len(actors))]
    for x, (actor, detail) in zip(positions, actors):
        c.parts.append(f'<line x1="{x}" y1="95" x2="{x}" y2="{height-18}" class="life"/>')
        c.node(int(x - 116), 18, 232, actor, detail)
    for i, (source, target, label, tone) in enumerate(steps):
        a, b, y = positions[source], positions[target], 147 + i * 80
        lines = label.split('\n') if '\n' in label else textwrap.wrap(label, width=34)
        text = '\n'.join(lines)
        if source == target:
            c.arrow([(a, y), (a + 70, y), (a + 70, y + 18), (a, y + 18)],
                    text, (a + 15, y - 14 - 18 * (len(lines) - 1)), tone)
        else:
            c.arrow([(a, y), (b, y)], text,
                    ((a + b) / 2, y - 12 - 18 * (len(lines) - 1)), tone,
                    dashed=tone == 'control')
    return Diagram(name, title, caption, 'sequence', c.svg())


def architecture() -> Diagram:
    c = Canvas('architecture-01', 'One device, shared state, and the network', 525)
    c.boundary(18, 18, 560, 489, 'This device')
    c.boundary(608, 18, 274, 489, 'Network')
    c.node(38, 85, 234, 'UI / host app', 'Android · desktop · SDK')
    c.node(322, 85, 234, 'ProfileStore', 'identity · groups · keys')
    c.node(38, 255, 234, 'Runtime / controller', 'apply local and remote work')
    c.node(322, 255, 234, 'Group worker', 'encode / decode messages')
    c.node(38, 425, 234, 'Shared map state', 'the UI displays this state')
    c.node(322, 425, 234, 'NetworkBus', 'queues for transports')
    c.node(630, 255, 230, 'Server / transport', 'deliver and replay envelopes')
    c.arrow([(155, 161), (155, 255)], 'user action', (155, 204))
    c.arrow([(439, 161), (439, 255)], 'identity + keys', (439, 204), 'state')
    c.arrow([(272, 293), (322, 293)], 'command', (297, 245))
    c.arrow([(155, 331), (155, 425)], 'update', (155, 373))
    c.arrow([(439, 331), (439, 425)], 'envelope', (439, 373), both=True)
    c.arrow([(556, 463), (745, 463), (745, 331)], 'send / receive', (725, 442), both=True)
    return Diagram('architecture-01', c.title,
                   'The UI displays shared state. The runtime processes messages; a surface or window is only where that state is drawn.',
                   'flow', c.svg())


def diagrams() -> list[Diagram]:
    """The guide's fixed set of diagrams, ordered by topic."""
    return [
        architecture(),
        grid('protocol-01', 'What goes over the network',
             'Application commands are encoded into a group payload, then wrapped in an Envelope. Discovery packets use a separate body; LocalMapBatch stays on disk.',
             ['Application', 'Group payload', 'Outer envelope'], [[
                 ('ApplicationContent', 'timestamp + one command'),
                 ('Choose group mode', 'static key or transport-only'),
                 ('Envelope', 'routing IDs + one body'),
             ], [
                 ('DiscoveryPacket', 'invite · presence · group event'),
                 ('DiscoveryPayload', 'signed control packet'),
                 ('Envelope', 'same outer container'),
             ]], [['encode', 'wrap'], ['encode', 'wrap']], ['main', 'control']),
        sequence('groups-01', 'Invite a member',
                 'The invitation targets a signing key, never a callsign. The recipient validates the invite before joining; a declined invite does not install a group.',
                 [('Owner / admin', 'inviting device'), ('New member', 'recipient device'), ('Other members', 'already in the group')], [
                     (0, 0, 'Check role; prepare targeted invite', 'control'),
                     (0, 1, 'Invite + roster + wrapped group key', 'main'),
                     (1, 1, 'Verify invitation; user accepts', 'control'),
                     (1, 0, 'Signed decision / joined event', 'main'),
                     (0, 0, 'Reconcile pending invitation', 'control'),
                     (0, 2, 'Send updated roster', 'main'),
                 ]),
        grid('groups-02', 'Leave, remove, or delete',
             'Every recipient checks the signer and authority. A removed member or deleted group is removed locally and produces a notification. Other members update their roster.',
             ['Who acts', 'GroupEvent', 'Receiver applies'], [[
                 ('Member leaves', 'delete a non-owned group'),
                 ('GroupMemberLeft', 'signed by that member'),
                 ('Update roster', 'member has left'),
             ], [
                 ('Owner / admin', 'remove a named member'),
                 ('GroupMemberRemoved', 'target signing key'),
                 ('Target removes group', 'others update the roster'),
             ], [
                 ('Owner deletes group', 'end the group for everyone'),
                 ('GroupDeleted', 'signed by the owner'),
                 ('Remove local group', 'notify remaining members'),
             ]], [['send', 'verify'], ['send', 'verify'], ['send', 'verify']], ['control'] * 3),
        sequence('security-01', 'A static-key message',
                 'The relay carries ciphertext. The receiver resolves the sender, verifies the signature, decrypts, and checks replay before applying the command. Any failed check stops processing.',
                 [('Sender', 'group codec'), ('Relay', 'no group decryption'), ('Receiver', 'group worker + controller')], [
                     (0, 0, 'Encode, encrypt, then sign', 'control'),
                     (0, 1, 'Envelope with ciphertext', 'main'),
                     (1, 2, 'Forward the same envelope', 'main'),
                     (2, 2, 'Find sender; verify signature', 'control'),
                     (2, 2, 'Decrypt; check replay policy', 'control'),
                     (2, 2, 'Apply command to local state', 'state'),
                 ]),
        grid('message-delivery-01', 'Queued is not delivered',
             'Dispatched means a local transport queue accepted the bytes. Server acceptance and remote application happen later; none proves every peer received the message.',
             ['Sending device', 'Server', 'Receiving device'], [[
                 ('NetworkBus queue', 'encoded group envelope'),
                 ('Accept and store', 'validate · deduplicate · cursor'),
                 ('Verify and apply', 'group worker → controller'),
             ], [
                 ('No queue accepts', 'bounded in-memory outbox'),
                 ('Retry when possible', 'coalesce · expire · retry'),
                 ('No delivery guarantee', 'overflow / expiry can drop work'),
             ]], [['send', 'forward'], ['later', 'limited']], ['main', 'control']),
        sequence('message-delivery-02', 'Reconnect and catch up',
                 'Live arrivals are buffered during catch-up. Save replay progress only when the active host accepted synchronization; a stale generation, rejection, or overflow requires recovery.',
                 [('Network client', 'history + live stream'), ('Server', 'stored envelopes'), ('App runtime', 'receives source-tagged work')], [
                     (0, 1, 'Open stream; fetch from checkpoint', 'control'),
                     (1, 0, 'Store ID + history + watermark', 'main'),
                     (0, 2, 'Deliver history with its source', 'main'),
                     (0, 0, 'Check active connection generation', 'control'),
                     (0, 2, 'Complete synchronization', 'control'),
                     (2, 0, 'Accepted: save progress; flush live', 'state'),
                 ]),
        grid('platform-profile-01', 'Start with the local profile',
             'The platform selects the storage backend. ProfileStore restores identity, groups, and settings before services use them. An unreadable profile is not silently replaced by a new identity.',
             ['On this device', 'ProfileStore', 'Shared services'], [[
                 ('Platform config', 'choose OS adapters'),
                 ('Load profile', 'primary; try backup if needed'),
                 ('PlatformContext', 'share initialized handles'),
             ], [
                 ('New installation', 'no stored identity yet'),
                 ('Create identity', 'save profile with OS protection'),
                 ('Runtime and UI', 'use the same profile state'),
             ]], [['initialize', 'restore'], ['initialize', 'share']], ['state', 'state']),
        grid('location-presence-01', 'Location and activity are separate',
             'A member can be active with location disabled. Presence refreshes activity and display name; received PLI builds track history locally, without broadcasting track batches.',
             ['Local input', 'Felrax processing', 'Group members'], [[
                 ('GPS / radio / manual', 'fix with measurement time'),
                 ('Location policy', 'selected source + reporting'),
                 ('PLI update', 'position + callsign + time'),
             ], [
                 ('Member activity', 'no GPS fix required'),
                 ('Group presence', 'identity + display name + time'),
                 ('Member list', 'refresh activity and callsign'),
             ]], [['choose', 'send'], ['observe', 'send']], ['main', 'control']),
        grid('persistence-01', 'Save and restore map state',
             'The background writer protects journal records. Failed writes leave work pending. Startup merges disk records without overwriting newer in-memory changes or resurrecting deletions.',
             ['Runtime memory', 'Storage worker', 'Local disk'], [[
                 ('Objects change', 'mark affected IDs dirty'),
                 ('Capture and protect', 'short lock; encode outside it'),
                 ('Append journal', 'protected record + sync'),
             ], [
                 ('Merge restored state', 'newer memory changes win'),
                 ('Load valid records', 'recover from backup if needed'),
                 ('Journal / snapshot', 'objects + replay checkpoints'),
             ]], [['batch', 'write'], ['merge', 'read']], ['state', 'state'], (1,)),
        sequence('persistence-02', 'Do not save a cursor ahead of its data',
                 'The runtime defers a checkpoint while replay, protocol results, or application work remains. Processing order is enforced; background disk flushing can still fail.',
                 [('Network client', 'replay progress'), ('Runtime', 'protocol + dispatcher'), ('Local map store', 'protected journal')], [
                     (0, 1, 'Stage server checkpoint', 'control'),
                     (1, 1, 'Drain inbound and replay work', 'control'),
                     (1, 1, 'Wait for protocol-worker barrier', 'control'),
                     (1, 1, 'Apply decoded results', 'state'),
                     (1, 2, 'Idle: stage checkpoint with state', 'state'),
                     (2, 2, 'Flush protected journal records', 'state'),
                 ]),
        sequence('host-lifecycle-01', 'Recreate the surface, keep the runtime',
                 'The render thread owns surface changes. Android waits up to 750 ms for teardown acknowledgement; a timeout is logged and does not prove GPU work completed. The application runtime has its own lifetime.',
                 [('Android view / JNI', 'surface callbacks'), ('Render thread', 'owns surface + GPU work'), ('Runtime', 'shared application state')], [
                     (0, 1, 'Surface created + window reference', 'main'),
                     (1, 1, 'Attach surface; configure size', 'control'),
                     (2, 1, 'Shared map state for drawing', 'state'),
                     (0, 1, 'Surface destroyed', 'control'),
                     (1, 1, 'Cancel touches; detach; release', 'control'),
                     (1, 0, 'Acknowledge teardown', 'control'),
                     (0, 1, 'Next surface: attach again', 'main'),
                 ]),
        grid('server-relay-01', 'Store first, then forward',
             'Headers declare routing selections, not membership authority. Static payload signatures are checked; transport-only depends on deployment trust. Live delivery failure can still leave stored history.',
             ['Client request', 'Relay', 'Delivery'], [[
                 ('Envelope + headers', 'declared device and groups'),
                 ('Validate and store', 'limits · UID dedup · SQLite'),
                 ('Filtered subscribers', 'bounded live queues'),
             ], [
                 ('Reconnect', 'store ID + saved cursor'),
                 ('History query', 'subject to retention limits'),
                 ('Replay missing work', 'preserve delivery source'),
             ]], [['submit', 'fan out'], ['fetch', 'replay']], ['main', 'control']),
        sequence('plugins-01', 'Grant a plugin only what it needs',
                 'The trusted launcher registers a token and capability set. Connecting does not grant every permission: each command is checked, and publication completes through later events.',
                 [('Trusted launcher', 'chooses capabilities'), ('PluginHost', 'session + authorization'), ('Plugin client', 'local API caller')], [
                     (0, 1, 'Register token + allowed capabilities', 'control'),
                     (0, 2, 'Pass launch token', 'control'),
                     (2, 1, 'Connect: token + requested capabilities', 'main'),
                     (1, 2, 'Session + granted capabilities', 'control'),
                     (2, 1, 'Command with request ID', 'main'),
                     (1, 1, 'Check permission; dispatch work', 'control'),
                     (1, 2, 'Response; later observation events', 'main'),
                 ]),
        grid('plugins-02', 'Recover after an event gap',
             'A session event queue is bounded. After Overflow, the plugin refreshes snapshots rather than treating the remaining events as a complete history.',
             ['Runtime', 'Session queue', 'Plugin client'], [[
                 ('Observed change', 'apply subscription filters'),
                 ('Queue event', 'host-local event cursor'),
                 ('Poll / wait', 'consume observations'),
             ], [
                 ('Queue is full', 'old entries are dropped'),
                 ('Overflow marker', 'then the current event'),
                 ('Refresh snapshot', 'recover the observed state'),
             ]], [['observe', 'read'], ['record', 'recover']], ['main', 'control']),
        grid('tak-01', 'TAK data through the CoT adapter',
             'Incoming CoT is mapped into Felrax objects. Outgoing Felrax objects and PLI use their configured TAK publication paths. TAK group names are separate from Felrax group IDs and keys.',
             ['TAK server', 'ICP / Felrax adapter', 'Felrax application'], [[
                 ('CoT event', 'from a configured server'),
                 ('TAK transport', 'connection + CoT parser'),
                 ('MapController', 'upsert or remove object'),
             ], [
                 ('CoT destination', 'configured TAK server'),
                 ('Outbound selection', 'object / PLI policy'),
                 ('Felrax state', 'local object or PLI'),
             ]], [['receive', 'map'], ['publish', 'encode']]),
        grid('camera-01', 'Camera signaling and media',
             'Group commands advertise or signal a stream; encoded video frames follow RTP multicast or Iroh. Felrax group encryption applies to the signaling command, not automatically to those media bytes.',
             ['Sending device', 'Felrax / media path', 'Receiving device'], [[
                 ('Stream metadata', 'UpdateStream / camera signal'),
                 ('Group signaling', 'command in Felrax protocol'),
                 ('Remote participant', 'discovers the stream'),
             ], [
                 ('Encoded video', 'camera capture output'),
                 ('RTP multicast or Iroh', 'media transport'),
                 ('Media receiver', 'receive and decode frames'),
             ]], [['advertise', 'select'], ['stream', 'receive']], ['control', 'main']),
    ]


def render() -> list[Diagram]:
    """Regenerate standalone SVGs and their Markdown gallery."""
    output = ROOT / 'docs/diagrams'
    output.mkdir(exist_ok=True)
    figures = diagrams()
    expected = {figure.name + '.svg' for figure in figures}
    for stale in output.glob('*.svg'):
        if stale.name not in expected:
            stale.unlink()
    gallery = ['# Diagram exports', '',
               'Small maps and sequences, with one flow per figure. Teal shows the main path,',
               'amber control or recovery, and purple local state.', '',
               'Edit `scripts/docs/draw_diagrams.py` and run `python3 scripts/docs/draw_diagrams.py`.', '']
    for figure in figures:
        (output / (figure.name + '.svg')).write_text(figure.svg)
        page = figure.name.rsplit('-', 1)[0]
        gallery += [f'## {figure.title}', '', f'[Guide](../{page}.md) · [SVG]({figure.name}.svg)', '',
                    f'![{figure.title}]({figure.name}.svg)', '', figure.caption, '']
    (output / 'README.md').write_text('\n'.join(gallery))
    return figures


if __name__ == '__main__':
    print(f'Rendered {len(render())} SVG diagrams.')
