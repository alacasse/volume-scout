"""Drive the production GTK loop only inside the private panel sandbox."""

import os
import runpy
import select
import subprocess
import sys


def emit(*fields):
    print("P1", *fields, sep="\t", flush=True)


def mapped(root, kind):
    result = []
    child = root.get_first_child()
    while child is not None:
        if child.get_mapped():
            if isinstance(child, kind):
                result.append(child)
            result.extend(mapped(child, kind))
        child = child.get_next_sibling()
    return result


def named(root, kind, name, *, optional=False):
    matches = [w for w in mapped(root, kind) if w.get_name() == name]
    if optional and not matches:
        return None
    assert len(matches) == 1, f"expected one mapped {name}, found {len(matches)}"
    return matches[0]


def playbacks(window):
    rows = [w for w in mapped(window, Gtk.Box) if w.get_name().startswith("playback-")]
    assert rows, "missing mapped playbacks"
    return rows


def number(row, name):
    hidden = "compare-" if name == "stream-id" else "stream-"
    assert not any(w.get_name().startswith(hidden) for w in mapped(row, Gtk.Label))
    value = named(row, Gtk.Label, name).get_text()
    assert value.startswith("#") and row.get_name() == f"playback-{int(value[1:])}"
    return value


def state(row):
    image = named(row, Gtk.Image, "stream-mute")
    mute = named(row, Gtk.Label, "stream-state").get_text()
    assert image.get_tooltip_text() == mute
    assert image.get_icon_name() == {"Muted": "audio-volume-muted-symbolic",
                                     "Unmuted": "audio-volume-high-symbolic"}[mute]
    return mute


def cards(window):
    for row in playbacks(window):
        pid = number(row, "stream-id")
        gain = named(row, Gtk.Label, "stream-gain")
        ceiling = named(row, Gtk.Label, "stream-ceiling")
        dest = named(row, Gtk.Label, "stream-destination")
        assert gain.get_tooltip_text() == f"Gain · {gain.get_text()}"
        assert ceiling.get_tooltip_text() == f"Playback {pid} · Mixing ceiling {ceiling.get_text()}"
        assert dest.get_tooltip_text() == dest.get_text()
        emit("card", pid, gain.get_text(), ceiling.get_text(), state(row), dest.get_text())
    emit("cards")


COLUMNS = ("id", "gain", "ceiling", "mute", "left", "right", "levels", "positions", "destination")


def headings(window, active, arrow):
    header = named(window, Gtk.Box, "compare-headings")
    for button, field in zip(mapped(header, Gtk.Button), COLUMNS, strict=True):
        short = "Playback" if field == "id" else field.title()
        title = {"levels": "Received levels", "destination": "Destinations"}.get(field, short)
        assert button.get_name() == f"sort-{field}" and button.get_tooltip_text() == title
        label = button.get_child()
        assert isinstance(label, Gtk.Label) and label.get_mapped() and button.is_sensitive()
        assert label.get_text() == short + (arrow if field == active else "")


def comparison_widths(window):
    def bounds(widget):
        ok, rect = widget.compute_bounds(window)
        assert ok and rect.get_width() > 0
        return rect.get_x(), rect.get_width()

    header = named(window, Gtk.Box, "compare-headings")
    rows = playbacks(window)
    widths = []
    for field in COLUMNS[1:]:
        button = named(header, Gtk.Button, f"sort-{field}")
        title = bounds(button)
        for row in rows:
            label = named(row, Gtk.Label, f"compare-{field}")
            assert bounds(label) == title, (field, bounds(label), title)
            if field in ("left", "right"):
                assert label.get_layout().get_line_count() == 1
        if field in ("levels", "positions", "destination"):
            widths.append(button.get_width())
    return widths


def grow_comparison(window):
    headings(window, "id", " ↑")
    before = comparison_widths(window)
    width = window.get_width()

    def resized(widget, _clock):
        # Wait for both the X11 configure event and the idle layout pass.
        if widget.get_width() <= width or named(widget, Gtk.Button, "sort-levels").get_width() <= before[0]:
            return True
        after = comparison_widths(widget)
        assert all(new > old for new, old in zip(after, before, strict=True)), (before, after)
        emit("resized", *before, *after)
        return False

    window.set_default_size(1240, 800)
    window.add_tick_callback(resized)


def sort_gain(window, descending):
    headings(window, "gain", " ↓" if descending else " ↑")
    order = [number(row, "compare-id") for row in playbacks(window)]
    named(window, Gtk.Button, "sort-id" if descending else "sort-gain").emit("clicked")
    emit("descending" if descending else "ascending", *order)


def drawer(row, compact, gain, ceiling, mute):
    button = named(row, Gtk.ToggleButton, "stream-details")
    assert button.is_sensitive() and not button.get_active()
    assert [w.get_text() for w in mapped(button, Gtk.Label)] == ([] if compact else ["Details"])
    arrow = mapped(button, Gtk.Image)[-1]
    assert arrow.get_icon_name() == "pan-down-symbolic"
    button.emit("clicked")
    assert arrow.get_icon_name() == "pan-up-symbolic"
    labels = [w.get_text() for w in mapped(row, Gtk.Label)]
    a, b = [line for line in labels if line.startswith("Ch. ")]
    assert a.startswith("Ch. 1 · ") and b.startswith("Ch. 2 · ")
    a, b = a.removeprefix("Ch. 1 · "), b.removeprefix("Ch. 2 · ")
    assert f"Left {a} · Right {b}\nPositions · 3 · 4" in labels
    assert f"Gain {gain}  ·  Ceiling {ceiling}  ·  {mute}" in labels
    button.emit("clicked")
    assert not button.get_active()
    return a, b


def compare(window):
    assert named(window, Gtk.ToggleButton, "compare-now").get_active()
    headings(window, "id", " ↑")
    previous = -1
    for row in playbacks(window):
        pid = number(row, "compare-id")
        current = int(pid[1:])
        assert previous < current
        previous = current
        labels = [w for w in mapped(row, Gtk.Label) if w.get_name().startswith("compare-")]
        assert [w.get_name() for w in labels] == [f"compare-{k}" for k in (*COLUMNS, "links")]
        assert all(w.get_tooltip_text() == w.get_text() for w in labels[1:-1])
        cells = [w.get_text() for w in labels]
        mute = {"On": "Muted", "Off": "Unmuted"}[cells[3]]
        assert drawer(row, True, cells[1], cells[2], mute) == tuple(cells[4:6])
        journal = named(row, Gtk.Button, "compare-journal")
        assert journal.get_tooltip_text() == f"Journal for playback {pid}"
        emit("comparison", *cells)
    named(window, Gtk.ToggleButton, "show-streams").emit("clicked")
    emit("switched")


def sources(window):
    button = next(b for b in mapped(window, Gtk.ToggleButton)
                  if any(w.get_text() == "Sources" for w in mapped(b, Gtk.Label)))
    button.emit("clicked")
    expander = next(w for w in mapped(window, Gtk.Expander)
                    if w.get_label() == "Identities and sources")
    expander.set_expanded(True)
    report = expander.get_child()
    assert isinstance(report, Gtk.Label) and report.get_mapped() and report.get_selectable()
    emit("sources", report.get_text().replace("\n", "|"))
    expander.set_expanded(False)
    button.emit("clicked")


def controls(window):
    assert named(window, Gtk.ToggleButton, "show-streams").get_active()
    legend = next(w.get_parent() for w in mapped(window, Gtk.Label) if w.get_text() == "Playback")
    assert [w.get_text() for w in mapped(legend, Gtk.Label) if w.get_text()] == [
        "Playback", "1×", "Gain", "Ceiling", "Mute", "Destination"]
    for row in playbacks(window):
        pid = number(row, "stream-id")
        line = named(row, Gtk.Label, "stream-id").get_parent()
        assert [w.get_name()[7:] for w in mapped(line, Gtk.Widget)
                if w.get_parent() == line and w.get_name().startswith("stream-")] == [
            "id", "gain", "ceiling", "mute", "state", "destination", "details"]
        mute = state(row)
        a, b = drawer(row, False, named(row, Gtk.Label, "stream-gain").get_text(),
                      named(row, Gtk.Label, "stream-ceiling").get_text(), mute)
        emit("control", pid, mute, a, b)
    emit("controls")


def folded_readings(inspector, technical, links):
    assert technical.get_label() == "Reception details"
    technical.set_expanded(False)
    assert not technical.get_child().get_mapped()
    named(inspector, Gtk.Label, "history-link-title" if links else "history-setting-title")
    labels = [w for w in mapped(inspector, Gtk.Label) if not w.is_ancestor(technical)]
    for label in labels:
        if label.get_name() == "history-link-before":
            # Child order alone cannot detect a grid with reversed attachments.
            grid = label.get_parent()
            after = named(grid, Gtk.Label, "history-link-after")
            layout = grid.get_layout_manager()
            a, b = layout.get_layout_child(label), layout.get_layout_child(after)
            assert ((a.get_row() == b.get_row() and a.get_column() < b.get_column())
                    or (a.get_row() < b.get_row() and a.get_column() == b.get_column()))
    return "|".join(w.get_text().replace("\n", "|") for w in labels)


def technical_readings(technical, links):
    technical.set_expanded(True)
    # Include every mapped label in the disclosure body, even unnamed duplicates.
    labels = mapped(technical.get_child(), Gtk.Label)
    if links:
        named(technical, Gtk.Label, "history-link-receipt")
    values = []
    for label in labels:
        text = label.get_text()
        assert label.get_selectable() and text
        assert not any(c in text for c in "|\n\t\r")
        values.append(text)
    return "|".join(values)


def inspect(window):
    rows = named(window, Gtk.ListBox, "history-list")
    links = named(window, Gtk.ToggleButton, "history-filter-links").get_active()

    def header():
        label = named(window, Gtk.Label, "history-common", optional=True)
        return label.get_text() if label is not None else None

    common = header()
    count = 0
    while (row := rows.get_row_at_index(count)) is not None:
        rows.select_row(row)
        assert row.is_selected() and row.get_mapped() and header() == common
        count += 1

        def cell(name):
            return named(row, Gtk.Label, "history-" + name).get_text().replace("\n", "|")

        if common is not None:
            for field in ("history-opening", "history-app"):
                assert named(row, Gtk.Label, field, optional=True) is None
            app, opening = common.rsplit(" · ", 1)
        else:
            opening, app = cell("opening"), cell("app")
        assert named(window, Gtk.Label, "history-event-time").get_text() == cell("time")
        inspector = named(window, Gtk.Box, "history-inspector")
        technical = named(inspector, Gtk.Expander, "history-technical")
        comparison = folded_readings(inspector, technical, links)
        emit("row", cell("time"), opening, app, cell("summary"), comparison,
             technical_readings(technical, links))
    active, = [w for w in mapped(window, Gtk.ToggleButton)
               if w.get_name().startswith("history-filter-") and w.get_active()]
    assert active.get_label().split()[-1] == str(count)
    emit("inspected", "common" if common is not None else "rows")


def command(window, name):
    actions = {"controls": controls, "sources": sources, "cards": cards,
               "grow-comparison": grow_comparison, "read-comparison": compare, "inspect": inspect}
    if name in actions:
        actions[name](window)
    elif name == "compare":
        button = named(window, Gtk.ToggleButton, "compare-now")
        assert not button.get_active()
        button.emit("clicked")
        emit("switched")
    elif name == "sort-gain":
        headings(window, "id", " ↑")
        named(window, Gtk.Button, "sort-gain").emit("clicked")
        emit("switched")
    elif name in ("reverse-gain", "sort-id"):
        sort_gain(window, name == "sort-id")
    elif name == "wide":
        window.set_default_size(1160, 800)
        emit("resized")
    elif name == "history":
        named(window, Gtk.Button, "app-journal").emit("clicked")
        emit("opened")
    elif name == "empty-filters":
        buttons = [named(window, Gtk.ToggleButton, "history-filter-" + key)
                   for key in ("map", "tracking", "links")]
        assert all(not b.is_sensitive() and not b.get_active() for b in buttons)
        emit("empty", *(b.get_label() for b in buttons))
    elif name.startswith("filter-"):
        button = named(window, Gtk.ToggleButton, "history-" + name)
        assert button.is_sensitive()
        if not button.get_active():
            button.emit("clicked")
        assert button.get_active()
        emit("filtered")
    elif name == "home":
        next(b for b in mapped(window, Gtk.Button) if b.get_tooltip_text() == "Back to Home").emit("clicked")
        emit("home")
    elif name == "quit":
        window.close()
    else:
        raise ValueError(f"unknown bench command {name!r}")


def connections(view):
    fields = [view["coverage"].title()]
    for destination in view["destinations"]:
        node = destination["node"]
        for link in destination["links"]:
            source, target = link["output"], link["input"]
            assert target["node"] == node["id"]
            fields.append(",".join(map(str, (
                link["id"][1], source["node"][1], source["id"][1], source["channel"] or "-",
                node["id"][1], target["id"][1], target["channel"] or "-",
                node["kind"].title(), link["state"].title(),
            ))))
    return ";".join(fields)


def exercise(requests):
    from frontend.window import Panel, Session, run

    # Observe the frame *after* the ordinary GTK update. The driver compares
    # its openings with the independent Rust trace before inspecting widgets.
    update = Panel.update
    poll = Session.poll
    held = False

    def applied(panel, frame):
        update(panel, frame)
        data = panel.frame["snapshot"]
        groups = [app["open"] for app in data["apps"]] + [data["unattributed"]]
        emit("gtk", panel.frame["status"].title().replace("_", ""),
             *(f'{p["id"]}:{connections(p["connections"])}'
               for group in groups if group for p in group if p["connections"] is not None))

    def tick(session):
        nonlocal held
        # Only acknowledge a hold once the previous reply has been applied.
        # One command per production timer tick allows GTK to lay out changes.
        if not session.outstanding and select.select([sys.__stdin__], [], [], 0)[0]:
            name = sys.__stdin__.readline().strip()
            if name in ("hold", "release"):
                assert (name == "release") == held
                held = not held
                emit("held" if held else "released")
            else:
                command(session.panel.window, name)
        return True if held else poll(session)

    Panel.update = applied
    Session.poll = tick
    return run(demo=False, writer=requests)


def main():
    # libtest prints its own banner on stdout. Keep that and the trace on
    # the driver's pipe, separate from both directions of the JSON protocol.
    reader, writer = os.pipe()
    backend = subprocess.Popen(
        ["/panel-test", "--ignored", "--exact", "bench::integrated", "--nocapture", "--test-threads=1"],
        stdin=subprocess.PIPE, pass_fds=(writer,), env={**os.environ, "BENCH_REPLY_FD": str(writer)},
    )
    os.close(writer)
    with os.fdopen(reader, encoding="utf-8") as replies, backend:
        sys.stdin = replies
        try:
            result = exercise(backend.stdin)
        finally:
            sys.stdin = sys.__stdin__
            backend.stdin.close()
            replies.close()
            try:
                status = backend.wait(timeout=5)
            except subprocess.TimeoutExpired:
                backend.kill()
                raise
            if status:
                raise RuntimeError("panel backend test failed")
    if result == 0:
        emit("end")
    return result


if __name__ == "__main__":
    runpy.run_path("/bench/run.py")["check_inside"]("/run/relay", sys.argv[1:], panel=True)
    sys.path.insert(0, "/")
    from frontend.common import Gtk
    sys.exit(main())
