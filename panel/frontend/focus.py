"""Keep focus, selection and intentional scroll positions across reflows."""

from gi.repository import GLib, Gtk


def selection_bounds(label):
    if isinstance(label, Gtk.Label):
        selected, start, end = label.get_selection_bounds()
        if selected:
            return start, end
    return None


def _viewports(target):
    parent = target.get_parent()
    while parent:
        if isinstance(parent, Gtk.Viewport):
            yield parent
        parent = parent.get_parent()


def reveal_focus(target):
    # Work outwards before the inner scroll has triggered allocation.
    moved = 0
    for viewport in _viewports(target):
        adjustment = viewport.get_vadjustment()
        ok, bounds = target.compute_bounds(viewport)
        if not ok or not adjustment:
            continue
        old = adjustment.get_value()
        top = old + bounds.get_y() - moved
        bottom = top + bounds.get_height()
        if top < old:
            adjustment.set_value(top)
        elif bottom > old + adjustment.get_page_size():
            adjustment.set_value(bottom - adjustment.get_page_size())
        moved += adjustment.get_value() - old


def restore_focus(target, selection=None):
    root = target.get_root()
    if not root:
        return
    # Reparenting is not keyboard navigation. Leave manually hidden
    # controls offscreen, including when reselecting a label for Copy.
    scrolling = [v for v in _viewports(target) if v.get_scroll_to_focus()]
    for viewport in scrolling:
        viewport.set_scroll_to_focus(False)
    try:
        if isinstance(target, Gtk.Text):
            target.grab_focus_without_selecting()
        elif isinstance(target, Gtk.Label):
            root.set_focus(target)
            if selection:
                target.select_region(*selection)
        else:
            target.grab_focus()
    finally:
        for viewport in scrolling:
            viewport.set_scroll_to_focus(True)


def _focused(page):
    root = page.get_root()
    target = root and root.get_focus()
    if target and target.is_ancestor(page):
        return target
    return None


def _visible_in(target, viewport):
    ok, bounds = target.compute_bounds(viewport)
    return (ok and bounds.get_y() + bounds.get_height() > 0
            and bounds.get_y() < viewport.get_height())


def _track_resize(page):
    native = page.get_native()
    surface = native and native.get_surface()
    if not surface:
        return
    layouts = 0

    def after_layout():
        nonlocal layouts
        layouts -= 1
        if layouts == 1:
            # A sort selector may now represent the original heading.
            target = _focused(page)
            if target and target.get_mapped():
                reveal_focus(target)
        if layouts:
            page.add_tick_callback(tick)

    def tick(*_):
        # Wait for allocation *and* the idle that moves cards. Under load
        # multiple frame ticks can precede a single idle.
        GLib.idle_add(after_layout)
        return GLib.SOURCE_REMOVE

    def resizing(*_):
        nonlocal layouts
        if layouts:
            layouts = 3
            return
        target = _focused(page)
        if target and target.get_mapped():
            ancestors = list(_viewports(target))
            if ancestors and all(_visible_in(target, v) for v in ancestors):
                layouts = 3
                page.add_tick_callback(tick)

    # Surface changes precede allocation. The button may already have
    # left the viewport by the time its page size changes.
    handlers = [surface.connect("notify::" + prop, resizing) for prop in ("width", "height")]

    def unrealized(widget):
        for handler in handlers:
            surface.disconnect(handler)
        widget.disconnect(unrealize)

    unrealize = page.connect("unrealize", unrealized)


def preserve_focus(bin, child):
    """Follow an Adw.BreakpointBin whose child is unmapped during reflow."""
    bin.connect("realize", _track_resize)
    pending = None

    def remember(*_):
        nonlocal pending
        target = _focused(bin)
        # Several breakpoints can pass before the first idle. Ignore
        # temporary GTK fallback focus until we restore the actual target.
        # Initial allocation can notify after mapping. There will be no
        # corresponding remap to consume a focus saved at that point.
        if target and pending is None and not child.get_mapped():
            pending = target, selection_bounds(target)

    def restore():
        nonlocal pending
        if pending and child.get_mapped():
            target, selection = pending
            pending = None
            if target.get_mapped():
                restore_focus(target, selection)

    def mapped(*_):
        if pending:
            GLib.idle_add(restore, priority=GLib.PRIORITY_HIGH_IDLE)

    def cancel(*_):
        nonlocal pending
        pending = None
        return False

    # Explicit navigation wins even when the page is temporarily unmapped.
    keys = Gtk.EventControllerKey()
    keys.connect("key-pressed", cancel)
    click = Gtk.GestureClick(button=0)
    click.connect("pressed", cancel)
    for controller in (keys, click):
        controller.set_propagation_phase(Gtk.PropagationPhase.CAPTURE)

    def watch(widget):
        for controller in (keys, click):
            widget.get_root().add_controller(controller)

    def unwatch(*_):
        cancel()
        for controller in (keys, click):
            window = controller.get_widget()
            if window:
                window.remove_controller(controller)

    bin.connect("map", watch)
    bin.connect("unmap", unwatch)
    bin.connect("notify::current-breakpoint", remember)
    child.connect("map", mapped)
