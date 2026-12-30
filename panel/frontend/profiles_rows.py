"""A single grid for saved settings, with selectable values at every width."""

from .common import (
    Gtk, Pango, accessible_label, draw_gain, label, scale_description, segmented_gauge,
)


# The header and all records use the same column proportions, including
# records with very long identifiers or channel lists.
WIDE = ((0, 0, 15), (15, 0, 11), (26, 0, 9), (35, 0, 8), (43, 0, 6))
STACKED = ((0, 0, 31), (0, 1, 31), (0, 2, 9), (9, 2, 12), (21, 2, 10))
VERTICAL = tuple((0, i, 1) for i in range(5))
GAP = 12


def natural(widget):
    return widget.measure(Gtk.Orientation.HORIZONTAL, -1)[1]


def text_width(label):
    # Hidden captions have a zero GTK request. Measure their text in the
    # same font even when we are currently showing column headings.
    return label.create_pango_layout(label.get_text()).get_pixel_size()[0]


def required_width(layout, widths):
    # GtkGrid distributes whole pixels to homogeneous columns. Leave a
    # gutter before the next field, and allow long keys and lists to wrap.
    unit = max((width + GAP + span - 1) // span
               for width, (_, _, span) in zip(widths, layout))
    return unit * sum(span for _, _, span in layout)


def arrangement(columns, rows, width):
    headings = [natural(columns.get_child_at(column, 0)) for column, _, _ in WIDE]
    wide = required_width(WIDE, headings)
    stacked = required_width(STACKED[2:], map(text_width, rows[0].captions)) if rows else 0
    for row in rows:
        if row.card.get_visible():
            widths = row.widths()
            wide = max(wide, required_width(WIDE, widths))
            stacked = max(stacked, required_width(STACKED[2:], widths[2:]))
    if width >= wide:
        return WIDE
    return STACKED if width >= stacked else VERTICAL


def text_label(text="", *classes):
    widget = label(text)
    attrs = Pango.AttrList()
    attrs.insert(Pango.attr_insert_hyphens_new(False))
    widget.set_attributes(attrs)
    for name in classes:
        widget.add_css_class(name)
    return widget


def secondary(text=""):
    return text_label(text, "vs-secondary", "vs-muted")


def limit_paragraph(widget):
    widget.set_max_width_chars(80)
    widget.set_halign(Gtk.Align.START)


def vertical(spacing=0):
    return Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=spacing)


def inset_box(orientation):
    return Gtk.Box(orientation=orientation, spacing=6, margin_start=14,
                   margin_end=14, margin_top=10, margin_bottom=10)


def column_titles(tr):
    grid = Gtk.Grid(column_homogeneous=True, vexpand=False)
    grid.add_css_class("vs-columns")
    titles = (tr("Name and criterion"), tr("Attribution"),
              tr("Saved gain"), tr("Mute"), tr("Levels"))
    for text, (column, row, span) in zip(titles, WIDE):
        heading = text_label(text)
        heading.set_vexpand(True)
        grid.attach(heading, column, row, span, 1)
    return grid


def explanation(tr, why):
    text = text_label(why)
    text.set_max_width_chars(30)
    button = Gtk.MenuButton(icon_name="help-about-symbolic", has_frame=False,
                            valign=Gtk.Align.CENTER, tooltip_text=why,
                            popover=Gtk.Popover(child=text))
    accessible_label(button, tr("About attribution"))
    return button


def describe(widget, text):
    widget.update_property([Gtk.AccessibleProperty.DESCRIPTION], [text])


def gain_bar(app, gain):
    gauge = Gtk.Box(margin_end=20, css_classes=["vs-profile-gauge"])
    bar = Gtk.DrawingArea(content_height=22, hexpand=True,
                          accessible_role=Gtk.AccessibleRole.PRESENTATION,
                          tooltip_text=scale_description(app))

    def draw(area, cr, width, height):
        ink = app.root.get_color()
        track = area.get_parent().get_color() if segmented_gauge(app.root) else None
        draw_gain(cr, width, height, gain, area.get_color(), ink, ink, track)

    bar.set_draw_func(draw)
    gauge.append(bar)
    return gauge


class Row:
    def __init__(self, app, profile):
        self.profile = profile
        self.card = Gtk.Grid(column_homogeneous=True, vexpand=False)
        self.card.add_css_class("vs-record")
        tr = app.tr
        title = text_label(profile["name"], "vs-profile-name")
        key = text_label(profile["key"], "vs-profile-key", "vs-muted")
        link = text_label(profile["source"], "vs-link")
        link.set_valign(Gtk.Align.CENTER)
        link.set_hexpand(True)
        describe(link, profile["why"])
        self.selectable = [title, link, key]
        info = vertical(3)
        info.set_valign(Gtk.Align.CENTER)
        info.set_vexpand(True)
        info.append(title)
        info.append(key)
        attribution = Gtk.Box(spacing=4)
        attribution.append(link)
        self.about = explanation(tr, profile["why"])
        attribution.append(self.about)
        self.groups = [info, attribution]
        self.captions = []
        headings = (tr("Gain"), tr("Mute"), tr("Levels"))
        for index, (heading, value) in enumerate(zip(headings, profile["values"])):
            field = text_label(value)
            accessible_label(field, tr("{heading} · {value}", heading=heading, value=value))
            self.selectable.append(field)
            group = vertical(4)
            group.set_valign(Gtk.Align.CENTER)
            caption = secondary(heading)
            group.append(caption)
            self.captions.append(caption)
            if index == 1:
                self.state = Gtk.Box(spacing=4)
                if profile["mute"] is not None:
                    icon = "audio-volume-muted-symbolic" if profile["mute"] else "audio-volume-high-symbolic"
                    self.state.append(Gtk.Image(icon_name=icon, accessible_role=Gtk.AccessibleRole.PRESENTATION))
                self.state.append(field)
                if profile["mute"]:
                    self.state.add_css_class("vs-silent")
                group.append(self.state)
            else:
                group.append(field)
                if index == 0 and profile["gain"] is not None:
                    field.add_css_class("vs-factor")
                    describe(field, scale_description(app))
                    group.append(gain_bar(app, profile["gain"]))
            self.groups.append(group)
        for widget in self.selectable:
            widget.set_selectable(True)
        # These limits bound natural requests, not displayed or copied text.
        title.set_max_width_chars(22)
        key.set_max_width_chars(25)
        link.set_max_width_chars(16)
        self.selectable[-1].set_max_width_chars(10)
        for index, group in enumerate(self.groups):
            self.card.attach(group, index, 0, 1, 1)

    def widths(self):
        title, link, key, gain, _, levels = self.selectable
        source = natural(link) + natural(self.about) + self.groups[1].get_spacing()
        return (max(natural(title), natural(key)), source,
                natural(gain), natural(self.state), natural(levels))

    def layout(self, layout):
        self.card.set_row_spacing(0 if layout == WIDE else 8)
        manager = self.card.get_layout_manager()
        for child, (column, row, span) in zip(self.groups, layout):
            cell = manager.get_layout_child(child)
            cell.set_column(column)
            cell.set_row(row)
            cell.set_column_span(span)
            child.set_margin_end(GAP if layout == WIDE or (layout == STACKED and row == 2) else 0)
        for caption in self.captions:
            caption.set_visible(layout != WIDE)
        for group in self.groups[2:]:
            group.set_valign(Gtk.Align.CENTER if layout == WIDE else Gtk.Align.START)
