"""Selected history event, measurement comparison and reception details."""

from math import floor, pi, tau

from .common import GLib, Gtk, cairo, label, restore_focus
from .history_rows import link_groups, link_heading, link_receipts

H = Gtk.Orientation.HORIZONTAL
V = Gtk.Orientation.VERTICAL


def _box(orientation, spacing, *classes):
    return Gtk.Box(orientation=orientation, spacing=spacing, css_classes=classes)


def _text(value, *classes):
    widget = label(value)
    for name in classes:
        widget.add_css_class(name)
    return widget


def _selectable(value, *classes):
    widget = _text(value, *classes)
    widget.set_selectable(True)
    widget.set_valign(Gtk.Align.START)
    return widget


def _centered(value, *classes):
    widget = _text(value, *classes)
    widget.set_xalign(0.5)
    widget.set_justify(Gtk.Justification.CENTER)
    return widget


def _heading(symbol, title):
    line = _box(H, 5, "vs-h-name")
    if symbol:
        line.append(Gtk.Image.new_from_icon_name(symbol))
    line.append(_selectable(title))
    return line


def _arrow():
    arrow = Gtk.Image.new_from_icon_name("go-next-symbolic")
    arrow.add_css_class("vs-h-arrow")
    return arrow


def _drawing(*classes, **properties):
    return Gtk.DrawingArea(
        accessible_role=Gtk.AccessibleRole.PRESENTATION,
        css_classes=classes,
        **properties,
    )


def _source(area, cr, alpha=None):
    color = area.get_color()
    cr.set_source_rgba(color.red, color.green, color.blue, color.alpha if alpha is None else alpha)


def _gauge(value, maximum, tone):
    bar = _drawing(tone, content_height=10, hexpand=True)

    def draw(area, cr, width, height):
        for fraction, alpha in ((1, 0.18), (value / maximum, 1)):
            _source(area, cr, alpha)
            cr.rectangle(0, (height - 4) / 2, width * fraction, 4)
            cr.fill()
        # The marker always represents unity, independently of the ceiling.
        cr.rectangle(floor(width / maximum), 0, 2, height)
        cr.fill()

    bar.set_draw_func(draw)
    return bar


def _diagram(channels, by_rank):
    order = channels["order"]
    first_side = order["before"][0][0]
    root = _box(V, 0, "vs-h-rule")
    grid = Gtk.Grid(column_homogeneous=True, column_spacing=6)
    for column, entries in ((0, order["before"]), (7, order["after"])):
        ends = Gtk.Box(orientation=V, homogeneous=True)
        for side, _ in entries:
            name, before, after = channels["rows"][side]
            value = f"{name}  {before}" if column == 0 else f"{after}  {name}"
            item = _text(value)
            item.set_selectable(True)
            item.set_xalign(1 if column == 0 else 0)
            item.set_margin_top(9 if by_rank else 15)
            item.set_margin_bottom(item.get_margin_top())
            ends.append(item)
        grid.attach(ends, column, 0, 3, 1)

    # Straight lines compare an unchanged vector by index. Otherwise the
    # lines follow the left and right sides through the reversal.
    def draw(area, cr, width, height):
        _source(area, cr)
        for n in (0, 1):
            y = height * (0.25 + n * 0.5)
            end = y if by_rank else height - y
            dashed = n == 1 if by_rank else n != first_side
            cr.set_line_width(2 if by_rank else 3)
            if dashed:
                cr.set_dash([7, 5])
            cr.move_to(4, y)
            cr.curve_to(width * 0.44, y, width * 0.56, end, width - 4, end)
            cr.stroke()
            cr.set_dash([])
            for x, cy in ((4, y), (width - 4, end)):
                cr.arc(x, cy, 3, 0, tau)
                cr.fill()

    lines = _drawing()
    lines.set_draw_func(draw)
    grid.attach(lines, 3, 0, 4, 1)
    root.append(grid)
    return root


def _row(name, left, right, changed=False):
    grid = Gtk.Grid(column_homogeneous=True)
    grid.add_css_class("vs-h-rule")
    grid.attach(name, 0, 0, 6, 1)
    grid.attach(left, 6, 0, 6, 1)
    if changed:
        grid.add_css_class("vs-h-change")
    grid.attach(_arrow() if changed else Gtk.Box(), 12, 0, 2, 1)
    grid.attach(right, 14, 0, 6, 1)
    return grid


def _value(value, missing=False):
    item = _centered(value, "numeric", "vs-h-level")
    item.set_selectable(True)
    if missing:
        item.add_css_class("vs-h-missing")
    return item


def _mute_image(enabled):
    return Gtk.Image.new_from_icon_name(
        "audio-volume-muted-symbolic" if enabled else "audio-volume-high-symbolic"
    )


def _cell(value, levels=None, new=False, muted=None, mute_icons=None):
    cell = _box(V, 2)
    cell.set_valign(Gtk.Align.CENTER)
    line = _box(H, 4)
    line.set_halign(Gtk.Align.CENTER)
    if muted is not None:
        icon = _mute_image(muted)
        line.append(icon)
        mute_icons.append(icon)
    item = _value(value, value == "—")
    if new:
        item.add_css_class("vs-h-after")
    if muted:
        line.add_css_class("vs-h-muted")
    line.append(item)
    cell.append(line)
    if levels is not None:
        a, b = levels
        cell.append(_gauge(b if new else a, max(a, b, 1.5), "vs-h-after" if new else "vs-muted"))
    return cell


def _single(entry, missing):
    line = _box(H, 8, "vs-h-rule")
    field = _text(entry["name"], "vs-h-name")
    field.set_hexpand(True)
    line.append(field)
    enabled = entry["mute"]
    if entry["id"] == "mute" and enabled is not None and not missing:
        line.append(_mute_image(enabled))
        if enabled:
            line.add_css_class("vs-h-muted")
    item = _value(entry["value"], missing)
    item.set_xalign(1)
    item.set_justify(Gtk.Justification.RIGHT)
    line.append(item)
    return line


def _section(title):
    return _text(title, "vs-h-stripe")


def _channel_row(tr, channels, index):
    name, a, b = channels["rows"][index]
    field = _box(V, 0)
    field.set_valign(Gtk.Align.CENTER)
    field.append(_text(name, "heading"))
    trend = channels["trends"][index]
    levels = None
    if trend is not None:
        caption = {
            "up": tr("↗ Up"),
            "down": tr("↘ Down"),
            "same": tr("Same"),
        }[trend]
        field.append(_text(caption, "caption", "vs-muted"))
        levels = channels["levels"][index]
    if levels is not None and levels[0] == levels[1]:
        # Center one value while matching the gauge length of adjacent rows.
        same = Gtk.Grid(column_homogeneous=True)
        same.add_css_class("vs-h-rule")
        same.attach(field, 0, 0, 6, 1)
        same.attach(Gtk.Box(), 6, 0, 4, 1)
        same.attach(_cell(a, levels), 10, 0, 6, 1)
        same.attach(Gtk.Box(), 16, 0, 4, 1)
        return same
    changed = levels is not None
    return _row(field, _cell(a, levels), _cell(b, levels, changed), changed)


def _channels(tr, grid, presentation, by_rank):
    ch = presentation["channels"]
    order = ch["order"] if ch else None
    if order:
        title = tr("Received order · by index") if by_rank else tr("Received order · by side")
        grid.append(_section(title))
        grid.append(_diagram(ch, by_rank))
    elif presentation["positions"] is not None:
        a, b = presentation["positions"]
        grid.append(_row(_text(tr("Positions"), "heading"), _value(a), _cell(b, new=True), True))
    if (
        ch
        and not (order and order["same_sides"])
        and (presentation["positions"] is None or any(a != b for _, a, b in ch["rows"]))
    ):
        grid.append(_section(tr("Channels") if ch["by_side"] else tr("Channels · by index")))
        for index in range(len(ch["rows"])):
            grid.append(_channel_row(tr, ch, index))
    if presentation["explanation"] and (order or (ch and not ch["by_side"])):
        grid.append(_text(presentation["explanation"], "vs-muted", "vs-h-note"))


def _tracking(tr, grid, event):
    count = len(event["affected"])
    if count == 1:
        title = event["title"]
    elif event["resumed"]:
        title = tr.plural(
            "Tracking resumed for {n} setting", "Tracking resumed for {n} settings", count
        )
    else:
        title = tr.plural(
            "Tracking interrupted for {n} setting", "Tracking interrupted for {n} settings", count
        )
    grid.append(_section(title))
    if event["resumed"]:
        grid.append(_text(event["note"], "vs-muted", "vs-h-note"))
    for field in event["fields"]:
        unknown = _value(field["unknown"], True)
        known = _value(field["value"])
        before, after = (unknown, known) if event["resumed"] else (known, unknown)
        grid.append(_row(_text(field["name"], "vs-h-name"), before, after))


def _symbol(item):
    if not item["pairs"]:
        return "dialog-information-symbolic" if item["tracking"] else "audio-speakers-symbolic"
    if len(item["pairs"]) != 1 or item["channels"] is not None or item["positions"] is not None:
        return "view-grid-symbolic"
    pair = item["pairs"][0]
    if pair["setting"] == "ceiling":
        return "go-top-symbolic"
    if pair["setting"] == "mute" and pair["values"][1]:
        return "audio-volume-muted-symbolic"
    return "audio-volume-high-symbolic"


def _title(symbol, text, name):
    title = _box(H, 8, "vs-h-heading")
    icon = Gtk.Image.new_from_icon_name(symbol)
    icon.set_icon_size(Gtk.IconSize.LARGE)
    icon.add_css_class("vs-accent")
    title.append(icon)
    caption = _selectable(text, "vs-h-title")
    caption.set_name(name)
    title.append(caption)
    return title


def _comparison(tr, body, item, mute_icons, by_rank):
    body.append(_title(_symbol(item), item["title"], "history-setting-title"))
    grid = _box(V, 0, "vs-h-matrix")
    head = _row(
        _text(tr("Setting")),
        _centered(tr("Before")),
        _centered(tr("After")),
    )
    head.add_css_class("vs-h-stripe")
    grid.append(head)
    for pair in item["pairs"]:
        levels = pair["values"] if pair["setting"] == "gain" else None
        mute = pair["setting"] == "mute"
        grid.append(
            _row(
                _text(pair["name"], "heading"),
                _cell(pair["from"], levels, False, pair["values"][0] if mute else None, mute_icons),
                _cell(pair["to"], levels, True, pair["values"][1] if mute else None, mute_icons),
                True,
            )
        )
    _channels(tr, grid, item, by_rank)
    for event in item["tracking"]:
        _tracking(tr, grid, event)
    unchanged = tr.plural("Unchanged setting", "Unchanged settings", len(item["identical_fields"]))
    for name, entries, missing in (
        (tr("New reference"), item["baseline_fields"], False),
        (unchanged, item["identical_fields"], False),
        (tr("Missing information"), item["missing_fields"], True),
    ):
        if entries:
            grid.append(_section(name))
            for entry in entries:
                grid.append(_single(entry, missing))
    body.append(grid)


def _pictogram(symbol):
    icon = _drawing("vs-h-symbol", "vs-muted", can_target=False, valign=Gtk.Align.START)

    def draw(area, cr, width, height):
        def line(x, y, end_x, end_y):
            cr.move_to(x, y)
            cr.line_to(end_x, end_y)

        cr.scale(width / 24, height / 24)
        _source(area, cr)
        cr.set_line_cap(cairo.LINE_CAP_ROUND)
        cr.set_line_join(cairo.LINE_JOIN_ROUND)
        cr.set_line_width(1.8)
        if symbol == "calendar":
            cr.rectangle(3, 5, 18, 16)
            line(7.5, 3, 7.5, 7)
            line(16.5, 3, 16.5, 7)
            line(3, 10, 21, 10)
            for x, y in ((7, 14), (11.5, 14), (16, 14), (7, 17.5), (11.5, 17.5)):
                line(x, y, x + 1, y)
        elif symbol == "plug":
            line(9, 3, 9, 8)
            line(15, 3, 15, 8)
            line(5, 8, 19, 8)
            cr.move_to(6.5, 8)
            cr.arc_negative(12, 11, 5.5, pi, 0)
            cr.line_to(17.5, 8)
            line(12, 16.5, 12, 21)
        elif symbol == "origin":
            cr.arc(6, 18, 2.5, 0, tau)
            cr.arc_negative(15, 15, 3, pi / 2, -pi / 2)
            cr.line_to(13.5, 12)
            cr.new_sub_path()
            cr.arc(7, 5.5, 3.3, pi, tau + 0.91)
            cr.curve_to(7.8, 9.1, 7, 9.1, 7, 10.2)
            line(7, 12.9, 7.01, 12.9)
        elif symbol == "ear":
            cr.arc(12, 9.5, 7.5, pi, tau + 0.16)
            cr.curve_to(19, 14.4, 15, 15.4, 13.8, 18.8)
            cr.curve_to(12.6, 23, 6, 22.6, 6, 18)
            cr.new_sub_path()
            cr.arc(12, 9.5, 4, pi, tau + 0.23)
            cr.move_to(8, 9.5)
            cr.curve_to(8, 11.9, 11.1, 10.7, 11.1, 13.4)
            cr.curve_to(11.1, 14.5, 10.5, 15.2, 9.7, 15.7)
        cr.stroke()

    icon.set_draw_func(draw)
    return icon


def _natural(widget):
    return widget.measure(H, -1)[1]


def _connector(previous, event, gap):
    track = _drawing("vs-muted", can_target=False)

    def draw(area, cr, width, height):
        x = _natural(previous) + 19
        end = width - _natural(event) - 21
        if end - x < 48:
            return
        y = previous.get_height() // 2 + 0.5
        mid = (x + end) / 2
        _source(area, cr)
        cr.set_line_width(1)
        cr.move_to(x + 5, y)
        if gap:
            cr.line_to(mid - 13, y)
            cr.move_to(mid + 13, y)
        cr.line_to(end - 9, y)
        cr.stroke()
        cr.set_line_width(2)
        cr.set_line_cap(cairo.LINE_CAP_ROUND)
        cr.arc(x, y, 4.5, 0, tau)
        if gap:
            for start in (mid - 5.5, mid + 0.5):
                cr.move_to(start, y + 6)
                cr.line_to(start + 5, y - 6)
        cr.stroke()
        _source(event, cr)
        cr.arc(end, y, 5, 0, tau)
        cr.fill()
        cr.set_line_width(1)
        cr.arc(end, y, 8.5, 0, tau)
        cr.stroke()

    track.set_draw_func(draw)
    return track


def _align(pair, name, data, available):
    row = available >= _natural(name) + _natural(data) + 12
    pair.set_orientation(H if row else V)
    data.set_hexpand(row)
    data.set_xalign(1 if row else 0)


def _thread(tr, receipt):
    root = _box(V, 14)
    root.set_margin_top(10)
    band = _box(V, 12, "vs-h-band")
    numbers = _box(H, 12)

    def number(n):
        return tr("No. {number}", number=n)

    def reference(n, caption):
        group = _box(V, 3)
        key = _selectable(number(n), "numeric", "vs-h-key")
        name = _selectable(caption, "vs-h-caption")
        group.append(key)
        group.append(name)
        group.set_hexpand(True)
        numbers.append(group)
        return key, name

    previous, first = reference(receipt["previous"], tr("Previous reading for this playback"))
    event, last = reference(receipt["event"], tr("Event reading"))
    event.add_css_class("vs-h-after")
    track = _connector(previous, event, receipt["gap"])
    overlay = Gtk.Overlay()
    overlay.set_child(numbers)
    overlay.add_overlay(track)
    band.append(overlay)
    rule = _drawing("vs-h-divider", content_height=1)
    band.append(rule)
    hint = tr("This window numbers observations for all playbacks in the order they arrive.")
    why = _selectable(hint, "vs-muted")
    if receipt["gap"]:
        question = tr("Why the gap?")
        why.set_markup(
            f"<b>{GLib.markup_escape_text(question)}</b> {GLib.markup_escape_text(hint)}"
        )
    band.append(why)
    root.append(band)
    facts = _box(V, 9)
    entries = []
    for symbol, name, value in (
        ("calendar", tr("Event date"), receipt["date"]),
        ("plug", tr("Audio connection"), number(receipt["connection"])),
        ("origin", tr("Origin of change"), tr("Unknown", context="Origin of change")),
    ):
        group = _box(H, 7)
        group.set_hexpand(True)
        icon = _pictogram(symbol)
        group.append(icon)
        pair = _box(V, 3)
        title = _selectable(name, "vs-muted")
        data = _selectable(value, "numeric", "vs-h-name")
        pair.append(title)
        pair.append(data)
        pair.set_hexpand(True)
        group.append(pair)
        facts.append(group)
        entries.append((icon, pair, title, data))
    root.append(facts)
    extras = []
    for extra in receipt["supplemental"]:
        group = _box(V, 6, "vs-h-extra")
        name = _selectable(extra["name"], "vs-h-name")
        group.append(name)
        if extra["event"] is not None:
            for key in ("previous", "event"):
                row = _box(V, 3)
                reading = _selectable(number(receipt[key]), "numeric", "vs-muted")
                data = _selectable(extra[key], "numeric")
                row.append(reading)
                row.append(data)
                group.append(row)
                extras.append((row, reading, data))
        else:
            data = _selectable(extra["previous"], "numeric")
            group.append(data)
            extras.append((group, name, data))
        root.append(group)

    # Measure translated text after allocation. Reorient existing labels in
    # place to preserve their selection and position in the focus chain.
    def reflow(divider):
        if divider.get_parent() is None:
            return
        width = divider.get_width()
        keys = _natural(previous) + _natural(event)
        groups = max(_natural(previous), _natural(first)) + max(_natural(event), _natural(last))
        stacked = width < max(keys + 88, groups + numbers.get_spacing())
        numbers.set_orientation(V if stacked else H)
        for item in (event, last):
            item.set_xalign(0 if stacked else 1)
        track.set_visible(not stacked)
        icon_space = _natural(entries[0][0]) + 7
        required = sum(
            max(_natural(title), _natural(data)) + icon_space for _, _, title, data in entries
        )
        columns = width >= required + 2 * facts.get_spacing()
        facts.set_orientation(H if columns else V)
        for _, pair, title, data in entries:
            _align(pair, title, data, 0 if columns else facts.get_width() - icon_space)
        for pair, title, data in extras:
            _align(pair, title, data, facts.get_width())

    def resized(divider, width, height):
        GLib.idle_add(reflow, divider)

    rule.connect("resize", resized)
    return root


def _archive(tr, body, record):
    archive = record["imported"]
    source = _heading(
        "document-open-symbolic",
        tr("Imported at startup · Origin unknown"),
    )
    source.add_css_class("vs-accent")
    body.append(source)
    body.append(_text(record["title"], "title-2", "vs-h-title"))
    key = _text(archive["key"], "monospace")
    key.set_selectable(True)
    body.append(key)
    values = _box(V, 2, "vs-block", "vs-wash")
    grid = Gtk.Grid(row_spacing=5, column_spacing=8)
    items = (
        (tr("Historical gain"), archive["gain"]),
        (tr("Mute"), archive["mute"]),
    )
    for index, (name, value) in enumerate(items):
        data = _text(value, "heading", "numeric")
        data.set_selectable(True)
        data.set_hexpand(True)
        data.set_xalign(1)
        data.set_justify(Gtk.Justification.RIGHT)
        grid.attach(_text(name), 0, index, 1, 1)
        grid.attach(data, 1, index, 1, 1)
    values.append(grid)
    body.append(values)
    return tr(
        "This entry has no time or playback number. Its key cannot tie it to a playback in this window."
    )


def _links(tr, body, record):
    def fact(name, text, *classes):
        widget = _selectable(text, *classes)
        widget.set_name("history-link-" + name)
        return widget

    links = record["links"]
    title, notes = link_heading(tr, links)
    body.append(_title("network-wired-symbolic", title, "history-link-title"))
    for note in notes:
        body.append(fact("context", note, "heading"))

    details = _box(V, 6)
    details.set_margin_top(8)
    for name, value in link_receipts(tr, links, record["time"]):
        details.append(fact(name, value, "numeric"))

    for name, group, occurrences in link_groups(tr, links):
        section = _box(V, 0, "vs-h-matrix")
        section.append(fact("destination", name, "vs-h-stripe"))
        if group:
            details.append(fact("group", group, "heading"))
        for item, ports in occurrences:
            kind = item["kind"]
            row = fact(kind, item["summary"], "vs-h-rule")
            if kind in ("added", "removed"):
                row.add_css_class("vs-h-change")
                row.add_css_class("vs-h-after")
            section.append(row)
            details.append(fact("ports", ports, "numeric"))
        body.append(section)
    return details


class Inspector:
    def __init__(self, app):
        self.tr = app.tr
        self.selected = None
        self.mute_icons = []
        self.root = Gtk.Box(
            orientation=V,
            spacing=10,
            name="history-inspector",
            margin_start=12,
            margin_end=12,
            margin_top=10,
            margin_bottom=12,
        )
        self.body = _box(V, 5, "vs-h-card", "vs-h-body")
        self.technical = Gtk.Expander(
            name="history-technical", css_classes=["vs-h-card", "vs-h-disclosure"]
        )
        self.root.append(self.body)
        self.root.append(self.technical)
        self.footnote = _text("", "vs-muted")
        footer = _box(H, 9, "vs-h-foot")
        self.ear = _pictogram("ear")
        footer.append(self.ear)
        footer.append(self.footnote)
        self.root.append(footer)

    def _empty_body(self):
        self.mute_icons.clear()
        while child := self.body.get_first_child():
            self.body.remove(child)

    def clear(self):
        # A correction can replace the selection's facts while a label has
        # focus. Move off the old subtree before GTK unparents it, without
        # moving the viewport or selecting text in the replacement.
        details = self.technical.get_child()
        if self.body.get_focus_child() or (details and details.get_focus_child()):
            restore_focus(self.technical)
        self._empty_body()
        self.technical.set_child(None)
        self.selected = None

    def show(self, record, narrow):
        # Resize in place. Only a new selection or corrected evidence may
        # replace selectable labels or reset the detail scroll position.
        if self.selected is record:
            for icon in self.mute_icons:
                icon.set_visible(not narrow)
            return False
        self.clear()
        self.selected = record
        comparison = record["comparison"]
        self.ear.set_visible(comparison is not None)
        self.technical.set_visible(record["imported"] is None)
        if record["imported"] is not None:
            self.footnote.set_text(_archive(self.tr, self.body, record))
            return True

        source = _heading(
            "",
            f'{record["title"]}  ·  {record["playback"]}',
        )
        source.add_css_class("vs-h-source")
        self.body.append(source)
        if comparison is not None:
            self.technical.set_child(_thread(self.tr, comparison["receipt"]))
            self.technical.set_label(self.tr("Reception details"))
            _comparison(self.tr, self.body, comparison, self.mute_icons, record["order_by_rank"])
            for icon in self.mute_icons:
                icon.set_visible(not narrow)
            self.footnote.set_text(self.tr("These settings do not measure what you hear."))
        elif record["links"] is not None:
            self.technical.set_child(_links(self.tr, self.body, record))
            self.technical.set_label(self.tr("Direct links"))
            self.footnote.set_text(self.tr(
                "These readings describe the selected event. See Home for current settings. They cannot establish audibility or who made a change."
            ))
        return True
