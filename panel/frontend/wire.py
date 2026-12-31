"""Validate decoded panel-contract v1 data before handing it to the UI.

Keep the JSON objects themselves. As in Serde, an omitted Option is None,
except where the contract explicitly requires a field even when null.
"""

import json
import math
import re


def _unique_keys(pairs):
    result = dict(pairs)
    if len(result) != len(pairs):
        raise ValueError("Duplicate panel field")
    return result


def decode(text):
    return json.loads(text, object_pairs_hook=_unique_keys)


def _require(condition):
    if not condition:
        raise ValueError("Invalid panel data")


def _text(value):
    _require(type(value) is str)
    # JSON escapes can introduce lone surrogates even on a valid UTF-8 pipe.
    value.encode("utf-8")


def _boolean(value):
    _require(type(value) is bool)


def _uint(value):
    _require(type(value) is int and 0 <= value < 2**64)


def _number(value):
    _require(type(value) in (int, float))
    try:
        _require(math.isfinite(value))
    except OverflowError as error:
        raise ValueError("Number outside the panel range") from error


def _code(*names):
    def check(value):
        _require(value in names)
    return check


def _nullable(check):
    def validate(value):
        if value is not None:
            check(value)
    return validate


def _object(*, optional=None, **required):
    def validate(value):
        _require(type(value) is dict)
        for key, check in required.items():
            _require(key in value)
            check(value[key])
        if optional:
            for key, check in optional.items():
                item = value.setdefault(key, None)
                if item is not None:
                    check(item)
    return validate


def _mapping(check):
    def validate(value):
        _require(type(value) is dict)
        for key, item in value.items():
            _text(key)
            check(item)
    return validate


def _list(check, length=None):
    def validate(value):
        _require(type(value) is list and (length is None or len(value) == length))
        for item in value:
            check(item)
    return validate


def _tuple(*checks):
    def validate(value):
        _require(type(value) is list and len(value) == len(checks))
        for check, item in zip(checks, value):
            check(item)
    return validate


def _language(value):
    _text(value)
    _require(len(value) <= 63 and re.fullmatch(r"[A-Za-z]{2,3}([-_][A-Za-z0-9]{1,8})*", value))


def validate_startup(settings, demo):
    """Check the launch data. An unavailable saved language is still valid."""
    _boolean(demo)
    _object(
        appearance=_code("system", "dark", "light"), language=_text, lang=_language,
        languages=_list(_object(id=_language, name=_text)), error=_nullable(_text),
        editable=_boolean, version=_text, license=_text,
    )(settings)
    ids = set()
    for item in settings["languages"]:
        _require(item["name"].strip() and item["id"] not in ids)
        ids.add(item["id"])
    _require(settings["lang"] in ids)
    saved = settings["language"]
    if saved != "system":
        _language(saved)
        _require(saved not in ids or saved == settings["lang"])


# Shared playback and link evidence.
_strings = _list(_text)
_levels = _list(_number)
_delta = _list(_number, 2)
_graph_id = _list(_uint, 3)
_state = _code("active", "allocating", "error", "init", "negotiating", "paused",
               "unknown", "unlinked")
_port = _object(id=_graph_id, node=_graph_id, optional=dict(channel=_text))
_node = _object(id=_graph_id, kind=_code("playback", "sink", "intermediate", "unknown"),
                label=_text, optional=dict(name=_text))
_link = _object(id=_graph_id, output=_port, input=_port, state=_state, state_text=_text)
_connections = _object(
    coverage=_code("discovering", "ready", "partial", "lost"),
    destinations=_list(_object(node=_node, links=_list(_link))),
)
_origin = _object(title=_text, keys=_strings, multiple=_boolean, initial_query=_text,
                  reason=_text, exact_reasons=_mapping(_text))
_playback = _object(
    id=_uint,
    optional=dict(identity=_uint, gain=_number, ceiling=_number, mute=_boolean,
                  channels=_levels, positions=_strings, connections=_connections, origin=_origin),
)


def _fact_item(item):
    if type(item) is str:
        _text(item)
    elif type(item) is list:
        if len(item) == 2:
            _list(_text, 2)(item)
        else:
            _tuple(_text, _text, _nullable(_text), _nullable(_text), _nullable(_uint))(item)
            _require(item[4] is None or item[4] <= 255)
    else:
        _number(item)


def _fact(value):
    if type(value) is list:
        _list(_fact_item)(value)
    elif type(value) is str:
        _text(value)
    elif type(value) is not bool:
        _number(value)


_measurement = _object(
    id=_uint, cells=_list(_text, 8), known=_list(_boolean, 8), complete=_boolean,
    facts=_list(_mapping(_fact), 8), gain_text=_text, ceiling_text=_text, mute_text=_text,
    channel_detail=_text, connection_summary=_text, links=_text, coverage_text=_text,
    destinations=_list(_object(title=_text, links=_text)), optional=dict(link_count=_uint),
)
_group_fields = _object(
    opening_terms=_strings, summary=_text, differences=_text, search=_text,
    highlights=_list(_object(id=_uint, facts=_strings)),
    orders=_list(_list(_list(_uint), 2)), identical=_list(_list(_uint)),
    titles=_list(_text, 8), measurements=_list(_measurement),
)


def _group(value):
    _group_fields(value)
    if value.get("empty_text") is not None:
        _object(main=_text, all=_text, search=_text)(value["empty_text"])


_member = _object(
    id=_uint, label=_text, criteria_text=_text, last_readings=_text, saved_text=_text,
    optional=dict(criteria=_object(optional=dict(app_id=_text, name=_text, binary=_text)),
                  last=_playback, last_ceiling=_tuple(_uint, _number)),
)
_application = _object(
    id=_uint, label=_text, favorite=_boolean, main=_boolean, app_summary=_text,
    details=_text, origin=_origin, members=_list(_member), group=_group,
    optional=dict(open=_list(_playback)),
)
_profile = _object(
    key=_text, kind=_code("app_id", "app_name", "shared_notification", "media_name",
                          "media_role", "node_name"),
    value=_text, name=_text, why=_text, source=_text, shared=_boolean, linked=_boolean,
    values=_list(_text, 3), search=_text,
    optional=dict(scope=_code("dedicated", "shared"), identity=_uint,
                  gain=_number, mute=_boolean, channels=_levels),
)


# History and recent events.
_link_port = _object(id=_graph_id, node=_graph_id, number=_uint, label=_text,
                     optional=dict(channel=_text))
_side = _object(output=_link_port, input=_link_port, state=_state, state_text=_text)
_occurrence = _object(kind=_code("added", "removed", "kept", "observed"), summary=_text,
                      optional=dict(before=_side, after=_side))
_destination = _object(id=_graph_id, occurrences=_list(_occurrence),
                       optional=dict(before=_text, after=_text))
_links = _object(
    kind=_code("change", "resumed", "interrupted"), event=_uint, date=_text,
    destinations=_list(_destination),
    optional=dict(interrupted_at=_uint, resumed_at=_uint, before_count=_uint, after_count=_uint),
)
_rows = _list(_list(_text, 3))
_entries = _list(_list(_text, 2))
_rank = _list(_tuple(_uint, _number), 2)
_channels = _object(
    title=_text, rows=_rows, levels=_list(_nullable(_delta)),
    trends=_list(_nullable(_code("up", "down", "same"))), by_side=_boolean,
    optional=dict(order=_object(before=_rank, after=_rank, same_sides=_boolean)),
)
_fields = _list(_object(
    id=_code("gain", "ceiling", "mute", "left", "right", "channels", "map"),
    name=_text, value=_text, unknown=_text, optional=dict(mute=_boolean),
))
_tracking = _object(resumed=_boolean, title=_text, note=_text, fields=_fields,
                    values=_entries, affected=_strings)
_supplement = _object(name=_text, previous=_text, optional=dict(event=_text))
_receipt = _object(previous=_uint, event=_uint, connection=_uint, date=_text,
                   supplemental=_list(_supplement), gap=_boolean)


def _note(value):
    if type(value) is str:
        _text(value)
    else:
        _object(channels=_rows)(value)


def _pair(value):
    _object(name=_text, setting=_code("gain", "ceiling", "mute"), to=_text,
            **{"from": _text})(value)
    _require("values" in value)
    if value["setting"] == "ceiling":
        _require(value["values"] is None)
    elif value["setting"] == "gain":
        _delta(value["values"])
    else:
        _list(_boolean, 2)(value["values"])


_evidence = _object(
    main=_strings, notes=_list(_note), title=_text, missing_fields=_fields,
    identical_fields=_fields, baseline_fields=_fields, missing=_entries, receipt=_receipt,
    identical=_entries, pairs=_list(_pair), baseline=_entries, tracking=_list(_tracking),
    explanation=_text, optional=dict(mute_text=_text, channels=_channels,
                                     positions=_list(_text, 2)),
)
_record = _object(
    time=_text, playback=_text, title=_text, change=_text, filters=_list(_boolean, 7),
    details=_text, search=_text,
    optional=dict(links=_links, imported=_object(key=_text, gain=_text, mute=_text),
                  order_by_rank=_boolean, comparison=_evidence),
)
_history = _object(index=_uint, title=_text, key=_text, record=_record,
                   optional=dict(gain=_number, mute=_boolean))
_reading = _object(
    epoch=_uint, received=_uint, opening=_uint,
    levels=_object(invalid=_boolean, optional=dict(
        gain=_number, ceiling=_number, mute=_boolean, channels=_levels, map=_strings,
        floor=_number, locked=_boolean, soft_mute=_boolean, soft_channels=_levels,
    )),
)
_change = _code("unknown", "baseline", "unchanged", "changed", "interrupted", "resumed")
_comparison = _object(after=_reading, gain=_change, ceiling=_change, mute=_change,
                      channels=_change, map=_change, optional=dict(before=_reading))
_event = _object(
    received=_uint, opening=_uint, label=_text, record=_record,
    settings=_object(mute=_boolean, channels=_boolean, map=_boolean, tracking=_boolean),
    optional=dict(app=_uint, at=_uint, gain=_delta, ceiling=_delta, path=_list(_connections, 2),
                  marker=_code("interrupted", "resumed"), resumed=_connections,
                  interrupted_at=_uint, resumed_at=_uint, comparison=_comparison),
)

_snapshot = _object(
    freshness=_code("unknown", "current", "stale"), apps=_list(_application),
    history=_list(_history), profiles=_list(_profile), unattributed_group=_group,
    optional=dict(unattributed=_list(_playback)),
)
_update = _object(
    status=_code("missing_socket", "offline", "discovering", "ready"),
    status_text=_text, status_detail=_text, warnings=_text, startup_errors=_text,
    history_failed=_boolean, save_error=_nullable(_text), profile_warning=_boolean,
    editable=_boolean, saves=_uint, scanning=_boolean, can_add_studio=_boolean,
    scan_status=_text, snapshot=_snapshot, recent=_list(_event),
    optional=dict(profile_diagnostic=_text),
)
_reply = _object(v=_uint, lang=_language, demo=_boolean, ok=_boolean, error=_nullable(_text),
                 quit=_boolean, pending=_boolean, update=_nullable(_update))


def validate_reply(reply, request):
    """Match Reply::valid_for. The session checks its own language and mode."""
    _reply(reply)
    _require(reply["v"] == 1 and reply["ok"] == (reply["error"] is None))
    op = request["op"]
    if op == "preferences":
        _require(reply["update"] is None)
    if op == "preferences" and reply["ok"]:
        _language(reply.get("next_lang"))
    else:
        _require(reply.get("next_lang") is None)
    if op == "quit":
        _require(reply["quit"] == reply["ok"])
    elif reply["quit"]:
        _require(op == "restart" and reply["ok"])
