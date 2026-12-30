"""Current playback rows, gain gauges and per-opening details."""

from decimal import Decimal
from weakref import ref

from .common import MAX_GAIN, Gtk, Pango, accessible_label, draw_color, draw_gain, segmented_gauge
from .home_widgets import (
    disclosure, journal, lookup, move_to, section, share_column, show, wrapping,
)

HORIZONTAL = Gtk.Orientation.HORIZONTAL
VERTICAL = Gtk.Orientation.VERTICAL


def level(app, value):
    if value is None:
        return app.tr("unknown")
    if value == 0:
        return "0"
    if 0.001 <= value < 10000:
        text = f"{value:.4f}".rstrip("0").rstrip(".")
    else:
        # Preserve very low nonzero measurements, including in compact rows.
        mantissa, exponent = f"{value:.3e}".split("e")
        text = f"{mantissa}e{int(exponent)}"
    return app.tr.decimal(text)


def exact_level(app, value):
    # Expand scientific notation without exposing binary rounding digits.
    text = format(Decimal(str(value)), "f").removesuffix(".0")
    return app.tr.decimal(text)


def mute_state(app, mute):
    if mute is None:
        return "dialog-question-symbolic", app.tr("Mute unknown")
    if mute:
        return "audio-volume-muted-symbolic", app.tr("Muted")
    return "audio-volume-high-symbolic", app.tr("Unmuted")


def _describe(widget, text):
    widget.set_tooltip_text(text)
    accessible_label(widget, text)


def _selectable(parent, *classes):
    label = wrapping()
    label.set_selectable(True)
    for name in classes:
        label.add_css_class(name)
    parent.append(label)
    return label


class LinkRows:
    def __init__(self, app):
        self.root, _ = section(app.tr("Direct links"), "network-wired-symbolic")
        self.coverage = _selectable(self.root, "vs-muted")
        self.rows = []

    def update(self, measurement):
        destinations = measurement["destinations"]
        show(self.coverage, measurement["coverage_text"])
        while len(self.rows) > len(destinations):
            for label in self.rows.pop():
                self.root.remove(label)
        for index, destination in enumerate(destinations):
            if index == len(self.rows):
                self.rows.append((
                    _selectable(self.root, "vs-accent", "heading"),
                    _selectable(self.root),
                ))
            route, links = self.rows[index]
            show(route, destination["title"])
            show(links, destination["links"])
        self.root.set_tooltip_text(measurement["links"])


def _draw_channel(widget, cr, width, height, channel_ref):
    channel = channel_ref()
    if channel is None:
        return
    if channel.reverse:
        cr.translate(width, 0)
        cr.scale(-1, 1)
    color = widget.get_color()
    step = width / 10
    segment = max(0, step - 2)
    for i in range(10):
        fraction = min(1, max(0, channel.level * 10 - i))
        for alpha, length in ((0.18, segment), (None, segment * fraction)):
            draw_color(cr, color, alpha)
            cr.rectangle(i * step + 1, height // 2 - 5, length, 10)
            cr.fill()


class Channel:
    def __init__(self, reverse):
        self.reverse = reverse
        self.root = Gtk.Box(orientation=HORIZONTAL, spacing=6)
        self.text = _selectable(self.root, "caption-heading")
        self.text.set_xalign(0.5)
        self.bar = Gtk.DrawingArea(hexpand=True, content_width=50, content_height=18)
        self.bar.add_css_class("vs-accent")
        self.bar.add_css_class("vs-meter")
        self.level = 0
        self.index = None
        self.bar.set_draw_func(_draw_channel, ref(self))
        if reverse:
            self.root.append(self.bar)
        else:
            self.root.prepend(self.bar)

    def update(self, app, index, value):
        if self.index == index and self.level == value:
            return
        self.index, self.level = index, value
        _describe(self.text, app.tr(
            "Channel {index} · {value}", index=index, value=exact_level(app, value)
        ))
        show(self.text, app.tr("Ch. {index} · {value}", index=index, value=level(app, value)))
        self.bar.queue_draw()


def _draw_meter(area, cr, width, height, reading_ref):
    reading = reading_ref()
    if reading is None:
        return
    draw_gain(
        cr, width, height, reading.gain, area.get_color(),
        reading.value.get_color(), reading.name.get_color(),
        reading.track.get_color() if segmented_gauge(reading.app.root) else None,
    )


class Reading:
    def __init__(self, app, id, columns, owner, matrix):
        self.app = app
        self.matrix = matrix
        self.title = app.tr("Playback #{opening}", opening=id)
        self.layout = None
        self.tile = Gtk.Box(orientation=VERTICAL, spacing=2, name=f"playback-{id}")
        self.tile.append(Gtk.Separator(orientation=HORIZONTAL))
        self.normal = Gtk.Box(orientation=VERTICAL)
        self.levels = Gtk.Box(orientation=HORIZONTAL, spacing=4, height_request=39)
        self.normal.append(self.levels)
        self.bottom = Gtk.Box(orientation=HORIZONTAL, spacing=6)
        self.individual = Gtk.Box(orientation=VERTICAL, spacing=2)
        for child in (self.normal, matrix.root, self.bottom, self.individual):
            self.tile.append(child)

        self.name = Gtk.Label(label=f"#{id}", name="stream-id", xalign=0, selectable=True)
        self.name.add_css_class("heading")
        accessible_label(self.name, self.title)
        self.gain = self.ceiling_value = None
        self.track = Gtk.Box(hexpand=True, css_classes=["vs-meter-track"])
        self.gauge = Gtk.DrawingArea(hexpand=True, content_width=28)
        self.track.append(self.gauge)
        self.gauge.add_css_class("vs-accent")
        self.gauge.add_css_class("vs-meter")
        self.gauge.set_draw_func(_draw_meter, ref(self))
        self.value = Gtk.Label(name="stream-gain", width_chars=5, selectable=True)
        self.ceiling = Gtk.Label(name="stream-ceiling", width_chars=5, selectable=True)
        for label in (self.value, self.ceiling):
            label.set_valign(Gtk.Align.CENTER)
            label.add_css_class("vs-mark")
        self.mute = Gtk.Image(name="stream-mute", margin_start=8)
        for group, widget in (
            (columns.id, self.name), (columns.scale, self.track), (columns.gain, self.value),
            (columns.ceiling, self.ceiling), (columns.mute, self.mute),
        ):
            share_column(group, widget)
            self.levels.append(widget)

        self.destination = wrapping()
        self.destination.set_name("stream-destination")
        self.normal.append(self.destination)
        self.bottom.append(matrix.count)
        self.state = wrapping()
        self.state.set_name("stream-state")
        self.state.set_wrap_mode(Pango.WrapMode.WORD)
        self.state.add_css_class("vs-mark")
        self.bottom.append(self.state)
        mirror = Gtk.Box(orientation=VERTICAL, spacing=8, margin_bottom=10)
        mirror.add_css_class("vs-wash")
        mirror.add_css_class("vs-drawer")
        self.individual.append(mirror)
        title = app.tr("Details")
        self.details = disclosure(title, mirror)
        self.details.set_name("stream-details")
        self.details.add_css_class("flat")
        self.details.add_css_class("vs-accent")
        accessible_label(self.details, app.tr("Details · {playback}", playback=self.title))
        share_column(columns.state, self.state, self.levels)
        share_column(columns.destination, self.destination, self.levels)
        share_column(columns.details, self.details, self.levels)
        self.bottom.append(self.details)
        self._build_details(mirror, columns, owner, id)

    def _build_details(self, mirror, columns, owner, opening):
        app = self.app
        self.mirror_header = Gtk.Box(orientation=VERTICAL, spacing=6)
        mirror.append(self.mirror_header)
        self.exact = _selectable(self.mirror_header, "heading")
        self.exact.set_hexpand(True)
        if owner is not None:
            log = journal(app, owner, opening, False)
            log.add_css_class("vs-accent")
            self.mirror_header.append(log)
        self.panels = Gtk.Box(orientation=VERTICAL, spacing=8)
        mirror.append(self.panels)
        channels, self.caption = section("", "audio-volume-high-symbolic")
        self.panels.append(channels)
        self.pair = Gtk.Box(orientation=HORIZONTAL, spacing=9)
        self.first = Channel(True)
        self.second = Channel(False)
        columns.channel.add_widget(self.first.text)
        columns.channel.add_widget(self.second.text)
        self.pair.append(self.first.root)
        self.pair.append(Gtk.Label(label=f"#{opening}"))
        self.pair.append(self.second.root)
        channels.append(self.pair)
        self.other = _selectable(channels, "vs-muted")
        self.positions = _selectable(channels)
        self.links = LinkRows(app)
        self.panels.append(self.links.root)
        self.footer = Gtk.Box(orientation=VERTICAL, spacing=8)
        note = wrapping()
        note.add_css_class("vs-muted")
        note.set_hexpand(True)
        note.set_text(app.tr(
            "Link states and settings do not tell us what is audible.",
        ))
        self.footer.append(note)
        self.footer.append(lookup(app, owner, opening))
        mirror.append(self.footer)

    def arrange(self, wide, comparing):
        if self.layout == (wide, comparing):
            return
        self.layout = wide, comparing
        self.normal.set_visible(not comparing)
        self.tile.set_spacing(0 if wide and comparing else 2)
        for line in (self.mirror_header, self.panels, self.footer, self.first.root, self.second.root):
            line.set_orientation(HORIZONTAL if wide else VERTICAL)
        self.panels.set_homogeneous(wide)
        self.second.root.reorder_child_after(self.second.text, self.second.bar if wide else None)
        self.matrix.root.set_visible(comparing)
        self.bottom.set_visible(not wide)
        for widget in (self.destination, self.state, self.mute):
            widget.set_visible(not comparing)
        parent = self.levels if wide else self.bottom
        move_to(self.mute, parent)
        self.mute.set_margin_start(8 if wide else 0)
        move_to(self.state, parent)
        move_to(self.destination, self.levels if wide else self.normal)
        if not wide or comparing:
            self.state.props.width_request = -1
            self.destination.props.width_request = -1
        self.state.set_max_width_chars(1 if wide else 48)
        self.state.set_hexpand(not wide)
        self.destination.set_hexpand(wide)
        self.destination.set_max_width_chars(1 if wide else 25)
        self.gauge.set_content_width(96 if wide else 28)
        self.details.get_child().get_first_child().set_visible(not (wide and comparing))
        move_to(self.details, self.matrix.actions if comparing and wide else parent)
        if not comparing:
            self.matrix.count.set_visible(False)

    def _update_gain(self, gain, text, exact):
        if self.gain == gain and self.value.get_text():
            return
        self.gain = gain
        app = self.app
        show(self.value, text)
        for name in ("vs-amber", "vs-accent", "vs-muted"):
            self.value.remove_css_class(name)
        if gain is None:
            self.value.add_css_class("vs-muted")
        else:
            self.value.add_css_class("vs-amber" if gain > 1 else "vs-accent")
        if gain is not None and gain > MAX_GAIN:
            tooltip = app.tr("{gain} · Above the 1.5× scale", gain=exact)
        else:
            tooltip = app.tr("Gain · {gain}", gain=exact)
        self.gauge.set_tooltip_text(tooltip)
        _describe(self.value, tooltip)
        self.gauge.queue_draw()

    def _update_ceiling(self, ceiling, text, exact):
        # The ceiling is an independent reading, never a scaling factor.
        if self.ceiling_value == ceiling and self.ceiling.get_text():
            return
        self.ceiling_value = ceiling
        app = self.app
        show(self.ceiling, text)
        if ceiling == 0:
            self.ceiling.add_css_class("vs-amber")
        else:
            self.ceiling.remove_css_class("vs-amber")
        _describe(self.ceiling, app.tr(
            "{playback} · Mixing ceiling {ceiling}", playback=self.title, ceiling=exact
        ))

    def update(self, playback, measurement):
        app = self.app
        summary = measurement["connection_summary"]
        if self.destination.get_text() != summary:
            show(self.destination, summary)
            self.destination.set_visible(self.normal.get_visible())
            self.destination.set_tooltip_text(summary)
            accessible_label(self.destination, f"{self.title} · {summary}")
        self.links.update(measurement)
        gain, ceiling = measurement["cells"][:2]
        self._update_gain(playback["gain"], measurement["gain_text"], gain)
        self._update_ceiling(playback["ceiling"], measurement["ceiling_text"], ceiling)
        icon, title = mute_state(app, playback["mute"])
        if self.mute.get_icon_name() != icon:
            show(self.state, title)
            self.state.set_visible(self.normal.get_visible())
            self.mute.set_from_icon_name(icon)
            _describe(self.mute, title)
            for widget in (self.state, self.mute):
                if playback["mute"]:
                    widget.add_css_class("vs-amber")
                else:
                    widget.remove_css_class("vs-amber")
        show(self.positions, measurement["channel_detail"])
        show(self.exact, app.tr(
            "Gain {gain}  ·  Ceiling {ceiling}  ·  {mute}", gain=gain, ceiling=ceiling, mute=title
        ))
        self._update_channels(playback, measurement)

    def _update_channels(self, playback, measurement):
        app = self.app
        channels = playback["channels"]
        stereo = measurement["known"][3]
        if stereo:
            show(self.caption, app.tr("Channels by side"))
        else:
            show(self.caption, app.tr("Channels · received order"))
        pair = channels is not None and len(channels) == 2
        self.pair.set_visible(pair)
        if pair:
            if stereo:
                self.first.bar.add_css_class("vs-left")
            else:
                self.first.bar.remove_css_class("vs-left")
            # Only a confirmed stereo pair may override received order.
            first = 1 if stereo and playback["positions"][0] in ("FR", "4") else 0
            self.first.update(app, first + 1, channels[first])
            self.second.update(app, 2 - first, channels[1 - first])
        if channels is None:
            show(self.other, app.tr("Channels unknown"))
        else:
            values = " · ".join(exact_level(app, value) for value in channels)
            show(self.other, app.tr("Channels  {values}", values=values))
