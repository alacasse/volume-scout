"""Keep focus, selection and intentional scroll positions across reflows."""

from gi.repository import Gdk, GLib, Gtk


def selection_bounds(label):
    if isinstance(label, Gtk.Label):
        selected, start, end = label.get_selection_bounds()
        if selected:
            return start, end
    return None


def selection_range(target):
    bounds = selection_bounds(target)
    # GtkLabel sorts the bounds. Since GTK 4.14 its AccessibleText
    # implementation also exposes which end moves on Shift+Arrow.
    if bounds and hasattr(Gtk, "AccessibleText") and isinstance(target, Gtk.AccessibleText):
        caret = Gtk.AccessibleText.__info__.find_vfunc("get_caret_position")
        if caret and caret(target.__gtype__, target) == bounds[0]:
            return bounds[::-1]
    return bounds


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
            # GTK can select the whole label as focus returns. A cleared
            # selection must survive a reflow just like a partial range.
            if target.get_selectable():
                target.select_region(*(selection or (0, 0)))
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
    # None means no tick queued. A cancelled tick (0) can still be reused
    # if another resize starts before the next frame.
    layouts = None
    traversals = []

    def cancel():
        nonlocal layouts
        traversals.clear()
        if layouts is not None:
            layouts = 0

    def defer_tab(direction, restoring):
        nonlocal layouts
        if not restoring and not layouts:
            return False
        # A reparented control can be mapped with its old allocation.
        # Wait for GTK to lay out the neighbours before moving focus.
        if layouts is None:
            page.add_tick_callback(tick)
        layouts = max(layouts or 0, 2)
        traversals.append(direction)
        return True

    def after_layout():
        nonlocal layouts
        if layouts == 1:
            # A sort selector may now represent the original heading.
            target = _focused(page)
            if target and target.get_mapped():
                if not traversals:
                    reveal_focus(target)
                else:
                    root = target.get_root()
                    for direction in traversals:
                        root.emit("move-focus", direction)
            traversals.clear()
        layouts = max(0, layouts - 1) or None
        if layouts:
            page.add_tick_callback(tick)

    def tick(*_):
        # Wait for allocation *and* the idle that moves cards. Under load
        # multiple frame ticks can precede a single idle.
        # Finish after the idle that restores a selected label. Otherwise
        # a second breakpoint can reveal GTK's temporary fallback instead.
        GLib.idle_add(after_layout, priority=GLib.PRIORITY_DEFAULT_IDLE + 1)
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
                if layouts is None:
                    page.add_tick_callback(tick)
                layouts = 3

    def realized(widget):
        native = widget.get_native()
        surface = native and native.get_surface()
        if not surface:
            return
        # Observe the surface before allocation can hide the focus.
        handlers = [surface.connect("notify::" + prop, resizing) for prop in ("width", "height")]

        def unrealized(widget):
            for handler in handlers:
                surface.disconnect(handler)
            widget.disconnect(unrealize)

        unrealize = widget.connect("unrealize", unrealized)

    page.connect("realize", realized)
    return cancel, defer_tab


def preserve_focus(bin, child):
    """Follow an Adw.BreakpointBin whose child is unmapped during reflow."""
    cancel_resize, defer_tab = _track_resize(bin)
    pending = None

    def remember(*_):
        nonlocal pending
        target = _focused(bin)
        # Several breakpoints can pass before the first idle. Ignore
        # temporary GTK fallback focus until we restore the actual target.
        # Initial allocation can notify after mapping. There will be no
        # corresponding remap to consume a focus saved at that point.
        if target and pending is None and not child.get_mapped():
            pending = target, selection_range(target)

    def restore(saved):
        nonlocal pending
        if pending is saved and child.get_mapped():
            target, selection = pending
            pending = None
            if target.get_mapped():
                restore_focus(target, selection)

    def mapped(*_):
        if pending:
            # Restore a heading before it changes shape. Selected labels
            # must wait for GTK to finish releasing the previous range.
            priority = GLib.PRIORITY_DEFAULT_IDLE if pending[1] else GLib.PRIORITY_HIGH_IDLE
            GLib.idle_add(restore, pending, priority=priority)

    def cancel(*_):
        nonlocal pending
        pending = None
        cancel_resize()
        return False

    def key_pressed(_, key, code, modifiers):
        nonlocal pending
        if key in (Gdk.KEY_Shift_L, Gdk.KEY_Shift_R):
            return False
        mask = modifiers & Gtk.accelerator_get_default_mod_mask()
        if (key not in (Gdk.KEY_Tab, Gdk.KEY_KP_Tab, Gdk.KEY_ISO_Left_Tab)
                or mask not in (0, Gdk.ModifierType.SHIFT_MASK)):
            return cancel()

        # Keep the original target until its restoring idle. In between,
        # GTK may give temporary focus to a control outside this page.
        if not pending:
            target = _focused(bin)
            if not target:
                return cancel()
            if not child.get_mapped():
                pending = target, selection_range(target)
        backwards = key == Gdk.KEY_ISO_Left_Tab or mask == Gdk.ModifierType.SHIFT_MASK
        direction = Gtk.DirectionType.TAB_BACKWARD if backwards else Gtk.DirectionType.TAB_FORWARD
        return defer_tab(direction, pending is not None)

    # Explicit navigation wins even when the page is temporarily unmapped.
    keys = Gtk.EventControllerKey()
    keys.connect("key-pressed", key_pressed)
    click = Gtk.GestureClick(button=0)
    click.connect("pressed", cancel)
    wheel = Gtk.EventControllerScroll(flags=Gtk.EventControllerScrollFlags.BOTH_AXES)
    wheel.connect("scroll", cancel)
    controllers = keys, click, wheel
    for controller in controllers:
        controller.set_propagation_phase(Gtk.PropagationPhase.CAPTURE)

    def watch(widget):
        for controller in controllers:
            widget.get_root().add_controller(controller)

    def unwatch(*_):
        cancel()
        for controller in controllers:
            window = controller.get_widget()
            if window:
                window.remove_controller(controller)

    bin.connect("map", watch)
    bin.connect("unmap", unwatch)
    bin.connect("notify::current-breakpoint", remember)
    child.connect("map", mapped)
