"""Selected history event, measurement comparison and reception details."""

from math import pi, tau

from .common import (
    GLib, GObject, Gtk, MAX_GAIN, Pango, cairo, draw_gain, label, mute_icon_name, natural,
    restore_focus, segmented_gauge, text_width,
)
from .history_rows import channel_title, link_groups, link_heading, link_receipts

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
    # A decorative icon must not impose its own minimum on each of the
    # twenty homogeneous columns during a fast resize, before the idle.
    slot = Gtk.Overlay(child=Gtk.Box(), can_target=False)
    slot.add_overlay(arrow)
    return slot


def _drawing(*classes, **properties):
    return Gtk.DrawingArea(
        accessible_role=Gtk.AccessibleRole.PRESENTATION,
        css_classes=classes,
        **properties,
    )


def _source(area, cr, alpha=None):
    color = area.get_color()
    cr.set_source_rgba(color.red, color.green, color.blue, color.alpha if alpha is None else alpha)


def _gauge(root, value, maximum, tone):
    track = _box(H, 0, "vs-h-track")
    bar = _drawing(tone, content_height=22, hexpand=True)

    def draw(area, cr, width, height):
        color = area.get_color()
        background = area.get_parent().get_color() if segmented_gauge(root) else None
        draw_gain(cr, width, height, value, color, color, root.get_color(), background,
                  maximum=maximum)

    bar.set_draw_func(draw)
    track.append(bar)
    return track


def _diagram(channels, by_rank, headers):
    order = channels["order"]
    first_side = order["before"][0][0]
    root = _box(V, 0, "vs-h-rule")
    grid = Gtk.Grid(column_homogeneous=True, column_spacing=6)
    for column, entries, header in ((0, order["before"], headers[0]), (7, order["after"], headers[1])):
        # The diagram still compares two columns when the table stacks.
        caption = _centered(header.get_text(), "vs-h-name")
        header.bind_property("visible", caption, "visible",
                             GObject.BindingFlags.SYNC_CREATE | GObject.BindingFlags.INVERT_BOOLEAN)
        grid.attach(caption, column, 0, 3, 1)
        ends = Gtk.Box(orientation=V, homogeneous=True)
        for side, _ in entries:
            if side >= len(channels["rows"]):
                continue
            name, before, after = channels["rows"][side]
            value = f"{name}  {before}" if column == 0 else f"{after}  {name}"
            item = _text(value)
            item.set_selectable(True)
            item.set_xalign(1 if column == 0 else 0)
            item.set_margin_top(9 if by_rank else 15)
            item.set_margin_bottom(item.get_margin_top())
            ends.append(item)
        grid.attach(ends, column, 1, 3, 1)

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
    grid.attach(lines, 3, 1, 4, 1)
    root.append(grid)
    return root


def _responsive(widget, arrange, *args):
    # Height also changes when the user changes the font at a fixed width.
    overlay = Gtk.Overlay(child=widget)
    probe = _drawing(can_target=False)
    overlay.add_overlay(probe)

    # A hidden page can be allocated before it maps. Measure it again on
    # return, coalescing rapid resize notifications into one layout pass.
    pending = False

    def reflow(probe):
        nonlocal pending
        pending = False
        if probe.get_mapped():
            arrange(probe, *args)

    def schedule(probe, *_):
        nonlocal pending
        if not pending:
            pending = True
            GLib.idle_add(reflow, probe)

    probe.connect("map", schedule)
    probe.connect("resize", schedule)
    return overlay


class _Matrix:
    """One set of column widths for the entire event, independent of its filter."""

    def __init__(self, tr, body, title=None):
        self.tr = tr
        self.grid = _box(V, 0, "vs-h-matrix")
        self.rows = []
        self.shared = []
        self.singles = []
        body.append(_responsive(self.grid, _arrange, self.rows, self.shared, self.singles))
        if title:
            self.headers = (_centered(tr("Before")), _centered(tr("After")))
            self.pair(_text(title), *self.headers, header=True)

    def append(self, widget):
        self.grid.append(widget)

    def pair(self, name, left, right, changed=False, *, header=False):
        row = Gtk.Grid(column_homogeneous=True, css_classes=["vs-h-rule"])
        if header:
            row.add_css_class("vs-h-stripe")
        elif changed:
            row.add_css_class("vs-h-change")
        arrow = _arrow() if changed else Gtk.Box()
        row.attach(name, 0, 0, 6, 1)
        captions = []
        for index, (value, title) in enumerate(((left, self.tr("Before")), (right, self.tr("After")))):
            if not header:
                caption = _text(title, "vs-muted", "caption")
                caption.set_visible(False)
                row.attach(caption, 0, index + 1, 6, 1)
                captions.append(caption)
            row.attach(value, 6 + 8 * index, 0, 6, 1)
            if index == 0:
                row.attach(arrow, 12, 0, 2, 1)
        self.rows.append((row, name, left, arrow, right, captions))
        self.append(row)

    def shared_level(self, name, value):
        # Match the bar width of a changed channel, even when only one
        # reading needs to be printed. The two spacers center it.
        row = Gtk.Grid(column_homogeneous=True, css_classes=["vs-h-rule"])
        first, last = Gtk.Box(), Gtk.Box()
        row.attach(name, 0, 0, 6, 1)
        row.attach(first, 6, 0, 4, 1)
        row.attach(value, 10, 0, 6, 1)
        row.attach(last, 16, 0, 4, 1)
        self.shared.append((row, name, first, value, last))
        self.append(row)

    def single(self, name, value, muted=False):
        line = _box(H, 8, "vs-h-rule")
        if muted:
            line.add_css_class("vs-h-muted")
        name.set_hexpand(True)
        line.append(name)
        value.set_halign(Gtk.Align.END)
        line.append(value)
        self.singles.append((line, name, value))
        self.append(line)


def _arrange(probe, rows, shared, singles):
    width = probe.get_width() - 14  # widest horizontal row padding
    for line, name, value in singles:
        fits = natural(name) + natural(value) + line.get_spacing() <= width
        line.set_orientation(H if fits else V)
        value.set_halign(Gtk.Align.END if fits else Gtk.Align.START)
    if not rows:
        return
    # The header may be hidden. Measure its captions with the same font
    # either way. Leave space between columns, even without an arrow.
    field = max(natural(row[1]) for row in (*rows, *shared)) + 6
    values = max(
        max(natural(left), natural(right)) if captions else max(text_width(left), text_width(right))
        for _, _, left, _, right, captions in rows
    ) + 6
    for _, _, _, value, _ in shared:
        values = max(values, natural(value) + 6)
    # Keep the familiar wide proportions. If names are shorter than the
    # two values, give each value another column before stacking.
    unit = width // 20
    if max(field, values) <= unit * 6:
        name_span, span = 6, 6
    elif field <= unit * 5 and values <= unit * 7 and unit >= 16:
        name_span, span = 5, 7
    else:
        name_span, span = 20, 14
    stacked = name_span == 20
    for row, name, first, value, last in shared:
        manager = row.get_layout_manager()
        label_cell = manager.get_layout_child(name)
        if label_cell.get_column_span() == name_span:
            continue
        label_cell.set_column_span(name_span)
        pad = (20 - name_span - span) // 2
        for spacer, column in ((first, name_span), (last, 20 - pad)):
            spacer.set_visible(not stacked)
            if not stacked:
                gap = manager.get_layout_child(spacer)
                gap.set_column(column)
                gap.set_column_span(pad)
        cell = manager.get_layout_child(value)
        cell.set_column(6 if stacked else name_span + pad)
        cell.set_column_span(span)
        cell.set_row(1 if stacked else 0)
        row.set_row_spacing(5 if stacked else 0)
    for row, name, left, arrow, right, captions in rows:
        manager = row.get_layout_manager()
        label_cell = manager.get_layout_child(name)
        if label_cell.get_column_span() == name_span:
            continue
        label_cell.set_column_span(name_span)
        arrow.set_visible(not stacked)
        if not stacked:
            middle = manager.get_layout_child(arrow)
            middle.set_column(name_span + span)
            middle.set_column_span(20 - name_span - 2 * span)
        if not captions:
            left.set_visible(not stacked)
            right.set_visible(not stacked)
        row.set_row_spacing(5 if stacked else 0)
        for caption in captions:
            caption.set_visible(stacked)
        for index, value in enumerate((left, right)):
            cell = manager.get_layout_child(value)
            cell.set_column(6 if stacked else (20 - span if index else name_span))
            cell.set_row(index + 1 if stacked else 0)
            cell.set_column_span(span)


def _value(value, missing=False):
    item = _centered(value, "numeric", "vs-h-level")
    item.set_selectable(True)
    if missing:
        item.add_css_class("vs-h-missing")
    return item


def _mute_image(enabled):
    return Gtk.Image(icon_name=mute_icon_name(enabled), accessible_role=Gtk.AccessibleRole.PRESENTATION)


def _cell(root, value, levels=None, new=False, mute=None):
    cell = _box(V, 2)
    cell.set_valign(Gtk.Align.CENTER)
    line = _box(H, 4)
    line.set_halign(Gtk.Align.CENTER)
    if mute is not None:
        line.append(_mute_image(mute))
        if mute:
            line.add_css_class("vs-h-muted")
    item = _value(value, value == "—")
    if new:
        item.add_css_class("vs-h-after")
    line.append(item)
    cell.append(line)
    if levels is not None:
        a, b = levels
        cell.append(_gauge(root, b if new else a, max(a, b, MAX_GAIN),
                           "vs-h-after" if new else "vs-h-before"))
    return cell


def _single(grid, entry, missing):
    value = _box(H, 8)
    if entry["id"] == "mute":
        value.append(_mute_image(entry["mute"]))
    value.append(_value(entry["value"], missing))
    grid.single(_text(entry["name"], "vs-h-name"), value, entry["mute"])


def _section(title):
    return _text(title, "vs-h-stripe")


def _channel_row(tr, grid, root, channels, index):
    name, a, b = channels["rows"][index]
    field = _box(V, 0)
    field.set_valign(Gtk.Align.CENTER)
    field.append(_text(name, "heading"))
    trends = channels["trends"]
    trend = trends[index] if index < len(trends) else None
    levels = None
    if trend is not None:
        caption = {
            "up": tr("↗ Up"),
            "down": tr("↘ Down"),
            "same": tr("Same"),
        }[trend]
        field.append(_text(caption, "caption", "vs-muted"))
        if index < len(channels["levels"]):
            levels = channels["levels"][index]
    if levels is not None and levels[0] == levels[1]:
        grid.shared_level(field, _cell(root, a, levels))
        return
    changed = levels is not None
    grid.pair(field, _cell(root, a, levels), _cell(root, b, levels, changed), changed)


def _channels(tr, grid, root, presentation, by_rank):
    ch = presentation["channels"]
    order = ch["order"] if ch else None
    if order:
        title = tr("Received order · by index") if by_rank else tr("Received order · by side")
        grid.append(_section(title))
        grid.append(_diagram(ch, by_rank, grid.headers))
    elif presentation["positions"] is not None:
        a, b = presentation["positions"]
        grid.pair(_text(tr("Positions"), "heading"), _value(a), _cell(root, b, new=True), True)
    if (
        ch
        and not (order and order["same_sides"])
        and (presentation["positions"] is None or any(a != b for _, a, b in ch["rows"]))
    ):
        grid.append(_section(tr("Channels") if ch["by_side"] else tr("Channels · by index")))
        for index in range(len(ch["rows"])):
            _channel_row(tr, grid, root, ch, index)
    explanation = presentation["explanation"]
    if ch and not ch["by_side"] and not explanation:
        explanation = tr("An index identifies the position in the list, not a speaker.")
    if explanation and (order or (ch and not ch["by_side"])):
        grid.append(_text(explanation, "vs-muted", "vs-h-note"))


def _tracking(tr, grid, event, *, tracking_only=False):
    count = len(event["affected"])
    if count == 1:
        title = None if tracking_only else event["title"]
    elif event["resumed"]:
        title = tr.plural(
            "Tracking resumed for {n} setting", "Tracking resumed for {n} settings", count
        )
    else:
        title = tr.plural(
            "Tracking interrupted for {n} setting", "Tracking interrupted for {n} settings", count
        )
    if title is not None:
        grid.append(_section(title))
    grid.append(_text(event["note"], "vs-muted", "vs-h-note"))
    for field in event["fields"]:
        unknown = _value(field["unknown"], True)
        known = _value(field["value"])
        if field["id"] == "mute":
            def state(value, muted):
                line = _box(H, 4)
                line.set_halign(Gtk.Align.CENTER)
                line.append(_mute_image(muted))
                line.append(value)
                return line

            unknown = state(unknown, None)
            known = state(known, field["mute"])
        before, after = (unknown, known) if event["resumed"] else (known, unknown)
        grid.pair(_text(field["name"], "vs-h-name"), before, after, True)


def _symbol(item):
    if not item["pairs"]:
        return "dialog-information-symbolic" if item["tracking"] else "audio-speakers-symbolic"
    if len(item["pairs"]) != 1 or item["channels"] is not None or item["positions"] is not None:
        return "view-grid-symbolic"
    pair = item["pairs"][0]
    if pair["setting"] == "ceiling":
        return "go-top-symbolic"
    if pair["setting"] == "mute":
        return mute_icon_name(pair["values"][1])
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


def _comparison(tr, body, record, root):
    item = record["comparison"]
    title = channel_title(record, tr) or item["title"]
    body.append(_title(_symbol(item), title, "history-setting-title"))
    grid = _Matrix(tr, body, tr("Setting"))
    for pair in item["pairs"]:
        levels = pair["values"] if pair["setting"] == "gain" else None
        before, after = pair["values"] if pair["setting"] == "mute" else (None, None)
        grid.pair(
            _text(pair["name"], "heading"),
            _cell(root, pair["from"], levels, mute=before),
            _cell(root, pair["to"], levels, True, after),
            True,
        )
    _channels(tr, grid, root, item, record["order_by_rank"])
    # Only a lone transition for one setting is fully named by the title.
    flags = record["filters"]
    tracking_only = flags[6] and sum(flags) == 1 and len(item["tracking"]) == 1
    for event in item["tracking"]:
        _tracking(tr, grid, event, tracking_only=tracking_only)
    unchanged = tr.plural("Unchanged setting", "Unchanged settings", len(item["identical_fields"]))
    for name, entries, missing in (
        (tr("New reference"), item["baseline_fields"], False),
        (unchanged, item["identical_fields"], False),
        (tr("Missing information"), item["missing_fields"], True),
    ):
        if entries:
            grid.append(_section(name))
            for entry in entries:
                _single(grid, entry, missing)


def _pictogram(symbol):
    icon = _drawing("vs-h-symbol", "vs-muted", can_target=False, valign=Gtk.Align.START)

    def draw(area, cr, width, height):
        def line(x, y, end_x, end_y):
            cr.move_to(x, y)
            cr.line_to(end_x, end_y)

        if not width or not height:
            return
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


def _connector(previous, event, gap):
    track = _drawing("vs-muted", can_target=False)

    def draw(area, cr, width, height):
        x = natural(previous) + 19
        end = width - natural(event) - 21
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
    row = available >= natural(name) + natural(data) + 12
    pair.set_orientation(H if row else V)
    data.set_hexpand(row)
    data.set_xalign(1 if row else 0)


def _reference(tr, numbers, number, caption):
    group = _box(V, 3)
    key = _selectable(tr("No. {number}", number=number), "numeric", "vs-h-key")
    name = _selectable(caption, "vs-h-caption")
    group.append(key)
    group.append(name)
    group.set_hexpand(True)
    numbers.append(group)
    return key, name


def _event_reference(tr, numbers, receipt):
    event, caption = _reference(tr, numbers, receipt["event"], tr("Event reading"))
    event.add_css_class("vs-h-after")
    return event, caption


def _fact(facts, symbol, name, value):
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
    return icon, pair, title, data


def _details():
    root = _box(V, 14)
    root.set_margin_top(10)
    return root


def _thread(tr, receipt):
    root = _details()
    band = _box(V, 12, "vs-h-band")
    numbers = _box(H, 12)
    previous, first = _reference(tr, numbers, receipt["previous"], tr("Previous reading for this playback"))
    event, last = _event_reference(tr, numbers, receipt)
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
    entries = [
        _fact(facts, "calendar", tr("Event date"), receipt["date"]),
        _fact(facts, "plug", tr("Audio connection"), tr("No. {number}", number=receipt["connection"])),
        _fact(facts, "origin", tr("Origin of change"), tr("Unknown", context="Origin of change")),
    ]
    root.append(facts)
    extras = []
    for extra in receipt["supplemental"]:
        group = _box(V, 6, "vs-h-extra")
        name = _selectable(extra["name"], "vs-h-name")
        group.append(name)
        if extra["event"] is not None:
            for key in ("previous", "event"):
                row = _box(V, 3)
                reading = _selectable(tr("No. {number}", number=receipt[key]), "numeric", "vs-muted")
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
    def reflow(probe):
        width = rule.get_width()
        keys = natural(previous) + natural(event)
        groups = max(natural(previous), natural(first)) + max(natural(event), natural(last))
        stacked = width < max(keys + 88, groups + numbers.get_spacing())
        numbers.set_orientation(V if stacked else H)
        for item in (event, last):
            item.set_xalign(0 if stacked else 1)
        track.set_visible(not stacked)
        icon_space = natural(entries[0][0]) + 7
        required = sum(
            max(natural(title), natural(data)) + icon_space for _, _, title, data in entries
        )
        columns = width >= required + 2 * facts.get_spacing()
        facts.set_orientation(H if columns else V)
        for _, pair, title, data in entries:
            _align(pair, title, data, 0 if columns else facts.get_width() - icon_space)
        for pair, title, data in extras:
            _align(pair, title, data, facts.get_width())

    return _responsive(root, reflow)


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


def _links(tr, body, links):
    def fact(name, text, *classes):
        widget = _selectable(text, *classes)
        widget.set_name("history-link-" + name)
        attrs = Pango.AttrList()
        attrs.insert(Pango.attr_insert_hyphens_new(False))
        widget.set_attributes(attrs)
        return widget

    def value(name, text, changed=False):
        widget = fact(name, text, "numeric")
        widget.set_valign(Gtk.Align.CENTER)
        widget.set_xalign(0.5)
        widget.set_justify(Gtk.Justification.CENTER)
        if changed:
            widget.add_css_class("vs-h-after")
        return widget

    title, notes = link_heading(tr, links)
    body.append(_title("network-wired-symbolic", title, "history-link-title"))
    # Keep the zero count in search, while showing "No visible links" once.
    if not (links["kind"] == "resumed" and links["after_count"] == 0):
        for note in notes:
            body.append(fact("context", note, "heading"))

    details = _details()
    band = _box(H, 12, "vs-h-band")
    event, caption = _event_reference(tr, band, links)
    event.set_name("history-link-receipt")
    icon, pair, date, value_date = _fact(band, "calendar", tr("Event date"), links["date"])

    def reflow(probe):
        width = band.get_width()
        required = max(natural(event), natural(caption)) + natural(icon) + 7 + band.get_spacing()
        columns = width >= required + max(natural(date), natural(value_date))
        band.set_orientation(H if columns else V)
        _align(pair, date, value_date, 0 if columns else width - natural(icon) - 7)

    details.append(_responsive(band, reflow))
    for name, text in link_receipts(tr, links):
        details.append(fact(name, text, "numeric", "vs-muted"))

    if links["kind"] == "change":
        grid = _Matrix(tr, body, tr("Visible links"))
        old, new = links["before_count"], links["after_count"]
        if old is not None and new is not None:
            grid.pair(fact("total", tr("Total"), "heading"), value("before", str(old)),
                      value("after", str(new), old != new), old != new)
    elif links["destinations"]:
        grid = _Matrix(tr, body)
    if links["destinations"]:
        details.append(fact("direction", tr("Playback ports → destination ports"), "heading"))
        for name, group, occurrences in link_groups(tr, links):
            grid.append(fact("destination", name, "vs-h-stripe"))
            if group:
                details.append(fact("group", group, "vs-h-name", "vs-h-extra"))
            for kind, channel, before, after, ports in occurrences:
                field = fact(kind, channel, "vs-h-name")
                field.set_valign(Gtk.Align.CENTER)
                changed = kind in ("added", "removed")
                if before is None:
                    grid.single(field, fact("after", after))
                else:
                    grid.pair(field, value("before", before), value("after", after, changed), changed)
                details.append(fact("ports", ports, "numeric"))
        details.append(fact("scope", tr("Port numbers apply only to this comparison."), "vs-muted"))
    if links["after_count"] == 0:
        body.append(fact("context", tr("No visible links"), "heading", "vs-h-note"))
    return details


class Inspector:
    def __init__(self, app):
        self.tr = app.tr
        self.selected = None
        self.panel = app.root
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
        while child := self.body.get_first_child():
            self.body.remove(child)

    def clear(self):
        # A correction can replace the selection's facts while a label has
        # focus. Move off the old subtree before GTK unparents it, without
        # moving the viewport or selecting text in the replacement.
        details = self.technical.get_child()
        if self.technical.get_mapped() and (
            self.body.get_focus_child() or (details and details.get_focus_child())
        ):
            restore_focus(self.technical)
        self._empty_body()
        self.technical.set_child(None)
        self.selected = None

    def show(self, record):
        # Resize in place. Only a new selection or corrected evidence may
        # replace selectable labels or reset the detail scroll position.
        if self.selected is record:
            return False
        self.clear()
        self.selected = record
        comparison = record["comparison"]
        self.ear.set_visible(comparison is not None)
        self.technical.set_visible(comparison is not None or record["links"] is not None)
        if record["imported"] is not None:
            self.footnote.set_text(_archive(self.tr, self.body, record))
            return True

        source = _heading(
            "",
            f'{record["title"]}  ·  {record["playback"]}',
        )
        source.add_css_class("vs-h-source")
        self.body.append(source)
        self.technical.set_label(self.tr("Reception details"))
        if comparison is not None:
            self.technical.set_child(_thread(self.tr, comparison["receipt"]))
            _comparison(self.tr, self.body, record, self.panel)
            self.footnote.set_text(self.tr("These settings do not measure what you hear."))
        elif record["links"] is not None:
            self.technical.set_child(_links(self.tr, self.body, record["links"]))
            self.footnote.set_text(self.tr(
                "Only direct links are shown. They do not establish audibility or a physical connection."
            ))
        else:
            self.footnote.set_text("")
            self.body.append(_selectable(record["details"]))
        return True
