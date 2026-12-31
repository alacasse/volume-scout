"""Content of a single journal or imported history row."""

from collections import Counter


def channel_summary(rows, tr):
    """Prioritize changed indices without losing the other rows in the inspector."""

    def describe(row):
        name, before, after = row
        if after == "—":
            return tr("{name} {value} (before)", name=name, value=before)
        if before == after or before == "—":
            return f"{name} {after}"
        return f"{name} {before} → {after}"

    if len(rows) <= 2:
        return " · ".join(map(describe, rows))
    changed = [row for row in rows if row[1] != row[2]]
    return " · ".join(map(describe, (changed or rows)[:2])) + " · …"


def channel_title(record, tr):
    """Only name a single channel if the retained comparison establishes a trend."""
    flags = record["filters"]
    if not flags[4] or sum(flags) != 1:
        return None
    channels = record["comparison"]["channels"]
    if not channels or channels["order"] or None in channels["trends"]:
        return None
    changes = [(row[0], trend) for row, trend in zip(channels["rows"], channels["trends"])
               if trend != "same"]
    if len(changes) != 1:
        return None
    name, trend = changes[0]
    if trend == "up":
        return tr("{channel} · Level rose", channel=name)
    return tr("{channel} · Level fell", channel=name)


def captions(record, tr):
    """Full caption and shorter search alias retained from earlier versions."""
    item = record["comparison"]
    if item is None:
        return record["change"], None
    main = item["main"]
    notes = [
        note if isinstance(note, str) else channel_summary(note["channels"], tr)
        for note in item["notes"]
    ]
    second = "\n" + " · ".join(notes) if notes else ""
    regular = " · ".join(main) + second
    compact = None
    if not record["filters"][6]:
        pairs = item["pairs"]
        channels = item["channels"]
        # The shared gain and ceiling result occupies one entry in main.
        if (len(pairs) == 3 and pairs[-1]["setting"] == "mute"
                and len(main) == 2 and item["mute_text"] is not None):
            compact = f"{main[0]} · {item['mute_text']}{second}"
        elif not pairs and channels and channels["order"] is not None:
            levels = " · ".join(f"{name} {after}" for name, _, after in channels["rows"])
            compact = f"{channels['title']}\n{levels}"
    return regular, compact


def event_symbol(record):
    from .common import Gtk, cairo

    _, _, _, _, channels, positions, tracking = record["filters"]
    by_rank = record["order_by_rank"]
    symbol = Gtk.DrawingArea(
        content_width=17, content_height=17, accessible_role=Gtk.AccessibleRole.PRESENTATION
    )

    def draw(area, cr, width, height):
        color = area.get_color()
        cr.set_source_rgba(color.red, color.green, color.blue, color.alpha)
        cr.set_line_width(1.5)
        cr.set_line_cap(cairo.LINE_CAP_ROUND)

        def stroke(*points):
            cr.move_to(*points[0])
            for point in points[1:]:
                cr.line_to(*point)
            cr.stroke()

        if tracking:
            stroke((1, 9), (5, 9), (7, 2), (10, 15), (12, 9), (16, 9))
        elif by_rank is not None:
            for y in (4, 13):
                end = y if by_rank else 17 - y
                stroke((1, y), (5, y), (12, end), (16, end))
                stroke((13, end - 3), (16, end), (13, end + 3))
        elif channels or positions:
            for y, x in ((3, 6), (8, 11), (13, 5)):
                stroke((2, y), (15, y))
                stroke((x, y - 2), (x, y + 2))
        else:
            for x, y in ((2, 11), (6, 8), (10, 5), (14, 2)):
                stroke((x, 14), (x, y))

    symbol.set_draw_func(draw)
    return symbol


def badge(record):
    from .common import Gtk

    flags = record["filters"]
    _, ceiling, path, muted, channels, positions, tracking = flags
    if path:
        icon, tone = "network-wired-symbolic", "vs-h-symbol"
    elif tracking:
        icon, tone = "dialog-information-symbolic", "vs-amber"
    elif positions:
        icon, tone = "object-flip-horizontal-symbolic", "vs-lilac"
    elif sum(flags) > 1:
        icon, tone = "view-grid-symbolic", "vs-h-symbol"
    elif muted:
        icon, tone = "audio-volume-muted-symbolic", "vs-amber"
    elif ceiling:
        icon, tone = "go-top-symbolic", "vs-wash"
    elif channels:
        icon, tone = "audio-speakers-symbolic", "vs-lilac"
    else:
        icon, tone = "audio-volume-high-symbolic", "vs-h-symbol"
    if not path and (positions or not (muted or ceiling)):
        widget = event_symbol(record)
    else:
        widget = Gtk.Image.new_from_icon_name(icon)
    widget.add_css_class("vs-badge")
    widget.add_css_class(tone)
    widget.set_valign(Gtk.Align.CENTER)
    return widget


def identity_group(content, record, name):
    from .common import Gtk, Pango

    # Interaction belongs to the row. The two labels can wrap as a group.
    identity = Gtk.FlowBox(
        can_target=False,
        can_focus=False,
        accessible_role=Gtk.AccessibleRole.PRESENTATION,
        selection_mode=Gtk.SelectionMode.NONE,
        activate_on_single_click=False,
        min_children_per_line=1,
        max_children_per_line=2,
        column_spacing=8,
        halign=Gtk.Align.START,
        css_classes=["vs-h-identity"],
    )
    opening = Gtk.Label(
        label=record["playback"],
        name="history-opening",
        xalign=0,
        ellipsize=Pango.EllipsizeMode.MIDDLE,
        css_classes=["vs-opening"],
    )
    identity.append(opening)
    identity.append(name)

    def tooltip(widget, x, y, keyboard, tip):
        if not opening.get_mapped() or not (
            opening.get_layout().is_ellipsized() or name.get_layout().is_ellipsized()
        ):
            return False
        tip.set_text(f"{name.get_text()} · {opening.get_text()}")
        return True

    content.set_has_tooltip(True)
    content.connect("query-tooltip", tooltip)
    return identity


def journal_row(row, common, split):
    from .common import GObject, Gtk, Pango, label

    record = row.record
    line = Gtk.Box(
        spacing=8, margin_start=12, margin_end=8,
        margin_top=6, margin_bottom=6, height_request=46,
    )
    content = Gtk.Box(
        orientation=Gtk.Orientation.VERTICAL,
        spacing=3,
        hexpand=True,
        valign=Gtk.Align.CENTER,
    )
    name = Gtk.Label(
        name="history-app",
        label=record["title"].replace("\0", "�"),
        xalign=0,
        single_line_mode=True,
        ellipsize=Pango.EllipsizeMode.END,
        hexpand=True,
    )
    summary = row.regular
    archive = record["imported"]
    if archive is not None:
        name.set_tooltip_text(name.get_text())
        name.add_css_class("heading")
        content.append(name)
        key = label(archive["key"])
        key.set_css_classes(["caption", "dim-label"])
        content.append(key)
        line.append(content)
        line.append(
            Gtk.Label(
                label=summary,
                xalign=1,
                single_line_mode=True,
                width_chars=8,
                max_width_chars=12,
                ellipsize=Pango.EllipsizeMode.END,
                tooltip_text=archive["gain"],
                css_classes=["heading"],
            )
        )
        return line

    line.append(
        Gtk.Label(name="history-time", label=record["time"], css_classes=["numeric", "vs-time"])
    )
    inverse = GObject.BindingFlags.SYNC_CREATE | GObject.BindingFlags.INVERT_BOOLEAN
    icon = badge(record)
    split.bind_property("collapsed", icon, "visible", inverse)
    line.append(icon)
    identity = identity_group(content, record, name)
    common.bind_property("visible", identity, "visible", inverse)
    content.append(identity)
    caption = label(summary)
    caption.set_name("history-summary")
    caption.add_css_class("heading")
    content.append(caption)
    line.append(content)
    return line


def link_heading(tr, links):
    """Describe actual occurrences, even when the totals cancel out."""
    if links["kind"] == "interrupted":
        return tr("Link tracking interrupted"), [tr("The complete set of links is unknown.")]
    old, new = links["before_count"], links["after_count"]
    if links["kind"] == "resumed":
        notes = [] if new is None else [tr("Observed at resumption · {count}", count=new)]
        return tr("Link tracking resumed"), notes

    notes = [tr("After resumption")] if links["interrupted_at"] is not None else []
    destinations = links["destinations"]
    if old == 1 and new == 0:
        title = tr("Last visible link removed")
    elif old == new == 1:
        title = tr("Link changed port") if len(destinations) == 1 else tr("Link changed destination")
    else:
        counts = Counter(
            item["kind"] for group in destinations for item in group["occurrences"]
        )
        changes = []
        if counts["added"]:
            changes.append(tr.plural("{n} link added", "{n} links added", counts["added"]))
        if counts["removed"]:
            changes.append(tr.plural("{n} link removed", "{n} links removed", counts["removed"]))
        title = " · ".join(changes)
    return title, notes


def link_aliases(tr, links, time):
    """Keep former titles and the timestamped disclosure searchable."""
    yield tr("Reception {number} · {date} · {time}", number=links["event"],
             date=links["date"], time=time)
    if links["kind"] == "change":
        a, b = links["before_count"], links["after_count"]
        if a is None or b is None:
            return
        yield tr("Visible links")
        yield tr("Total")
        if a == b:
            yield tr("Links · {count} → {count} · Ports changed", count=b)
        else:
            yield tr("Links · {before} → {after}", before=a, after=b)


def link_receipts(tr, links):
    event = links["event"]
    start, end = links["interrupted_at"], links["resumed_at"]
    if start is not None and start != event:
        yield "interruption", tr("Observation interrupted at {number}", number=start)
    if end is not None and end != event:
        yield "resumption", tr("Resumed at {number}", number=end)


def link_groups(tr, links):
    multiple = len(links["destinations"]) > 1
    for index, destination in enumerate(links["destinations"], 1):
        before, after = destination["before"], destination["after"]
        name = after or before or "—"
        if before and after and before != after:
            name = tr("{before} → {after}", before=before, after=after)
        group = None
        if multiple:
            name = tr("{number}. {name}", number=index, name=name)
            group = tr("Destination {number}", number=index)
        yield name, group, _link_ports(tr, destination["occurrences"])


def _channel(tr, side):
    a, b = side["output"], side["input"]
    code = a["channel"]
    if code and code == b["channel"]:
        if code == "FL":
            return tr("Left (FL)")
        if code == "FR":
            return tr("Right (FR)")
        return code
    return tr("{before} → {after}", before=code or a["label"], after=b["channel"] or b["label"])


def _link_ports(tr, items):
    def endpoints(side):
        return f'{side["output"]["label"]} → {side["input"]["label"]}'

    def channels(item):
        return {
            (side["output"]["channel"], side["input"]["channel"])
            for side in (item["before"], item["after"]) if side
        }

    # A replacement may have the very same channel names at both ends.
    # Its exact ports must be identifiable without relying on row order.
    counts = Counter()
    roles = Counter()
    for item in items:
        for pair in channels(item):
            counts[pair] += 1
            roles[item["kind"], pair] += 1
    for item in items:
        before, after = item["before"], item["after"]
        side = after or before
        if side is None:
            continue
        ports = endpoints(side)
        channel = _channel(tr, side)
        pairs = channels(item)
        if len(pairs) > 1:
            ports = tr("Before · {before} / After · {after}", before=endpoints(before), after=ports)
            channel = tr("Before · {before} / After · {after}",
                         before=_channel(tr, before), after=channel)
        if any(counts[key] > 1 for key in pairs):
            channel = ports
        kind = item["kind"]
        left = None
        if before:
            left = tr("Present · {state}", state=before["state_text"])
        if kind == "added":
            left = tr("Absent")
            right = tr("Added · {state}", state=side["state_text"])
            ports = tr("Added · {ports}", ports=ports)
        elif kind == "removed":
            right = tr("Removed")
            ports = tr("Removed · {ports}", ports=ports)
        elif kind == "kept":
            if len(pairs) == 1 and before and before["state"] == side["state"]:
                left = None
            right = tr("Kept · {state}", state=side["state_text"])
            ports = tr("Kept · {ports}", ports=ports)
        else:
            right = tr("Observed · {state}", state=side["state_text"])
            ports = tr("Observed · {ports}", ports=ports)
        # Two pairs can be observed (or kept) on the same channels
        # with different states. Keep each state next to its own ports.
        if any(roles[kind, key] > 1 for key in pairs):
            state = side["state_text"]
            if before and after and before["state"] != after["state"]:
                state = tr("{before} → {after}", before=before["state_text"], after=state)
            ports = tr("{ports} · {state}", ports=ports, state=state)
        yield kind, channel, left, right, ports
