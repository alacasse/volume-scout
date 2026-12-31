"""Application window, navigation and the lifetime of a panel session."""

from pathlib import Path
import sys

from . import APP_ID
from . import demo as demo_controls
from .common import (
    Adw, Gdk, Gio, GLib, Gtk, Notice, Pango, accessible_label, breakpoint,
    cairo, condition, follow_layout, inset, label, panel_style, setter,
)
from .dialogs import Dialogs
from .i18n import Translator
from .preferences import Preferences, defaults
from .protocol import Channel, Session


MIN_WIDTH = 280
HEADER_COMPACT_SP = 560
TAB_GAP = 6
TAB_INSET = 11


def _tab_icon(page):
    icon = Gtk.DrawingArea(
        content_width=18, content_height=18, halign=Gtk.Align.CENTER,
        valign=Gtk.Align.CENTER, accessible_role=Gtk.AccessibleRole.PRESENTATION,
    )

    def draw(area, cr, width, height):
        Gdk.cairo_set_source_rgba(cr, area.get_color())
        cr.scale(width / 24, height / 24)
        cr.set_line_width(1.9)
        cr.set_line_cap(cairo.LINE_CAP_ROUND)
        cr.set_line_join(cairo.LINE_JOIN_ROUND)
        if page == "home":
            cr.move_to(3, 10)
            for point in [(12, 3), (21, 10), (21, 21), (15, 21),
                          (15, 14), (9, 14), (9, 21), (3, 21)]:
                cr.line_to(*point)
            cr.close_path()
        elif page == "history":
            cr.arc(12, 12, 9, -3.03, 2.28)
            cr.move_to(1, 7)
            cr.line_to(3, 12)
            cr.line_to(8, 10)
            cr.move_to(12, 7)
            cr.line_to(12, 13)
            cr.line_to(16, 15)
        else:
            cr.move_to(2, 5)
            for point in [(10, 5), (12, 8), (22, 8), (22, 20), (2, 20)]:
                cr.line_to(*point)
            cr.close_path()
            cr.move_to(3, 11)
            cr.line_to(21, 11)
        cr.stroke()

    icon.set_draw_func(draw)
    return icon


class Notices:
    def __init__(self):
        content = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
        inset(content)
        content.set_margin_bottom(4)
        self.errors = Notice()
        self.profile = Notice()
        content.append(self.errors.row)
        content.append(self.profile.row)
        self.root = Gtk.ScrolledWindow(
            hscrollbar_policy=Gtk.PolicyType.NEVER, max_content_height=108,
            propagate_natural_height=True, child=content, visible=False,
        )

    def show(self, errors, profile="", blocking=True):
        errors_changed = self.errors.update(errors, True)
        profile_changed = self.profile.update(profile, blocking)
        if errors_changed or profile_changed:
            self.root.get_vadjustment().set_value(0)
        self.root.set_visible(bool(errors or profile))


def _pages(app):
    from .home import Home
    from .history import History
    from .profiles import Profiles

    return {"home": Home(app), "history": History(app), "profiles": Profiles(app)}


class Panel:
    def __init__(self, application, lang, demo, send, settings=None):
        self.lang = lang
        self.tr = Translator(lang)
        self.settings = settings or defaults(lang)
        self.preferences = Preferences(self.settings, demo, send, self._preferences_changed)
        self._apply_appearance()
        self.demo = demo
        self._send = send
        self.frame = None
        self.page = "home"
        self._visited = set()
        self._request = None
        self._refresh = None
        self._origin = None
        self.saving = False
        self.refresh_pending = False
        self.studio_pending = False
        self.action_error = None
        self.failed = False
        title = self.tr("Volume Scout — Demo") if demo else "Volume Scout"
        self.root = Adw.ToolbarView()
        self.window = Adw.ApplicationWindow(
            application=application, title=title, default_width=920, default_height=740,
            content=self.root,
        )
        panel_style(self.root)

        compact = breakpoint(HEADER_COMPACT_SP)
        self._header(compact)
        self._navigation(compact)
        self.notices = Notices()
        self.stack = Gtk.Stack(vexpand=True, hhomogeneous=False, vhomogeneous=False)
        self.pages = _pages(self)
        for page in self.pages.values():
            self.stack.add_child(page.root)
        content = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
        content.append(self.notices.root)
        content.append(self.stack)
        self.root.set_content(content)
        self.dialogs = Dialogs(self)
        self._warnings()
        if demo:
            self.menu = demo_controls.install(self)
            self.header.pack_end(self.menu)

            accessible_label(self.menu, self.tr("Demo"))
            follow_layout(self.header, self._demo_layout)

    def _demo_layout(self, compact):
        if compact:
            self.menu.set_icon_name("applications-science-symbolic")
        else:
            self.menu.set_label(self.tr("Demo"))

    def _apply_appearance(self):
        scheme = {
            "system": Adw.ColorScheme.DEFAULT,
            "light": Adw.ColorScheme.FORCE_LIGHT,
            "dark": Adw.ColorScheme.FORCE_DARK,
        }[self.preferences.current.appearance]
        Adw.StyleManager.get_default().set_color_scheme(scheme)

    def _preferences_changed(self):
        self._apply_appearance()
        self.dialogs.sync()
        self._warnings()

    def _warnings(self):
        frame = self.frame
        messages = [self.preferences.error, self.failed, self.action_error, frame and frame["warnings"]]
        self.notices.show(
            "\n".join(filter(None, messages)),
            (frame and frame["profile_diagnostic"]) or "",
            not frame or not frame["profile_warning"],
        )

    def _header(self, compact):
        self.header = Adw.HeaderBar(show_title=False, css_classes=["vs-top"])
        self.root.add_top_bar(self.header)
        self.back = Gtk.Button(
            icon_name="go-previous-symbolic",
            tooltip_text=self.tr("Back to Home"),
            visible=False,
        )
        self.back.add_css_class("vs-header-action")
        self.back.connect("clicked", lambda _: self.navigate("home"))
        self.header.pack_start(self.back)
        brand = Gtk.Box(spacing=9, margin_start=6)
        logo = Gtk.Image(
            icon_name=APP_ID, pixel_size=24, valign=Gtk.Align.CENTER,
            accessible_role=Gtk.AccessibleRole.PRESENTATION,
        )
        brand.append(logo)
        identity = Gtk.Box(valign=Gtk.Align.CENTER)
        title = label("Volume Scout")
        title.set_valign(Gtk.Align.CENTER)
        title.set_accessible_role(Gtk.AccessibleRole.HEADING)
        title.add_css_class("title")
        identity.append(title)
        self.subtitle = label(self.tr("Loading preferences and history…"))
        self.subtitle.set_natural_wrap_mode(Gtk.NaturalWrapMode.NONE)
        self.subtitle.set_valign(Gtk.Align.CENTER)
        self.subtitle.set_accessible_role(Gtk.AccessibleRole.STATUS)
        self.subtitle.add_css_class("subtitle")
        identity.append(self.subtitle)
        brand.append(identity)
        setter(compact, logo, "visible", False)
        setter(compact, brand, "margin-start", 0)
        setter(compact, self.header, "css-classes", ["vs-top", "vs-compact"])
        setter(compact, identity, "orientation", Gtk.Orientation.VERTICAL)
        self.header.pack_start(brand)

    def _tab(self, compact, page, title):
        content = Gtk.Box(
            spacing=TAB_GAP, margin_start=TAB_INSET, margin_end=TAB_INSET,
            halign=Gtk.Align.CENTER, valign=Gtk.Align.CENTER,
        )
        setter(compact, content, "margin-start", 0)
        setter(compact, content, "margin-end", 0)
        setter(compact, content, "orientation", Gtk.Orientation.VERTICAL)
        setter(compact, content, "spacing", 2)
        setter(compact, content, "valign", Gtk.Align.START)
        content.append(_tab_icon(page))
        text = label(title)
        text.set_natural_wrap_mode(Gtk.NaturalWrapMode.NONE)
        text.add_css_class("heading")
        text.set_xalign(0.5)
        text.set_justify(Gtk.Justification.CENTER)
        content.append(text)
        button = Gtk.ToggleButton(child=content, hexpand=True, css_classes=["flat"])
        accessible_label(button, title)
        # Clicking the active tab also leaves an application-specific view.
        button.connect("clicked", lambda _: self.navigate(page))
        return button

    def _navigation(self, compact):
        bar = Gtk.Box(spacing=4, halign=Gtk.Align.CENTER)
        self.tabs = {}
        for page, title in (
            ("home", self.tr("Home")),
            ("history", self.tr("History")),
            ("profiles", self.tr("Saved settings")),
        ):
            button = self._tab(compact, page, title)
            if self.tabs:
                button.set_group(self.tabs["home"])
            self.tabs[page] = button
            bar.append(button)
        self.tabs["home"].set_active(True)
        navigation = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, css_classes=["vs-navbar"])
        navigation.append(bar)

        # Measure width on the divider so wrapped labels can set the bar height.
        divider = Adw.BreakpointBin(width_request=MIN_WIDTH, height_request=1, child=Gtk.Separator())

        # Give whole words priority when GTK distributes space among the
        # compact tabs. Allow the longest words to break as needed so even
        # an unusually long translation cannot force a wider window.
        def wrap_words(nav, *_):
            labels = [button.get_child().get_last_child() for button in nav.get_first_child()]
            stacked = divider.get_current_breakpoint() is not None
            for text in labels:
                text.set_wrap_mode(Pango.WrapMode.WORD if stacked else Pango.WrapMode.WORD_CHAR)

            def minimum(widget):
                return widget.measure(Gtk.Orientation.HORIZONTAL, -1)[0]

            while stacked and labels and minimum(nav) > MIN_WIDTH:
                longest = max(labels, key=minimum)
                longest.set_wrap_mode(Pango.WrapMode.WORD_CHAR)
                labels.remove(longest)

        # Reconstruct the single-line width even when the icons are currently
        # above the text. Measuring the compact bar alone would oscillate.
        def fit(nav, *_):
            def natural(widget):
                return widget.measure(Gtk.Orientation.HORIZONTAL, -1)[1]

            width = natural(nav)
            for button in nav.get_first_child():
                box = button.get_child()
                width += sum(map(natural, box)) + TAB_GAP + 2 * TAB_INSET - natural(box)
            tabs = Adw.BreakpointCondition.new_length(
                Adw.BreakpointConditionLengthType.MAX_WIDTH, width, Adw.LengthUnit.PX
            )
            compact.set_condition(Adw.BreakpointCondition.new_or(condition(HEADER_COMPACT_SP), tabs))
            wrap_words(nav)

        navigation.connect("map", fit)
        for prop in ("gtk-font-name", "gtk-xft-dpi"):
            navigation.get_settings().connect_object("notify::" + prop, fit, navigation)

        divider.connect_object("notify::current-breakpoint", wrap_words, navigation)
        divider.add_breakpoint(compact)
        self.root.add_bottom_bar(divider)
        self.root.add_bottom_bar(navigation)

        # Bubble at the window: entries get first use of navigation keys.
        keys = Gtk.EventControllerKey()
        keys.connect("key-pressed", self._key)
        self.window.add_controller(keys)

    def _key(self, controller, key, code, modifiers):
        if self.failed or self.dialogs.active or self.dialogs.restart_dialog:
            return False
        mask = modifiers & Gtk.accelerator_get_default_mod_mask()
        if mask == Gdk.ModifierType.CONTROL_MASK and Gdk.KEY_1 <= key <= Gdk.KEY_3:
            self.navigate(("home", "history", "profiles")[key - Gdk.KEY_1])
        elif mask == Gdk.ModifierType.ALT_MASK and key == Gdk.KEY_Left and self.back.get_visible():
            self.navigate("home")
        else:
            return False
        return True

    def navigate(self, page, **context):
        self._request = page, context
        self.refresh()

    def refresh(self):
        if self.frame is not None and not self._refresh and not self.failed:
            self._refresh = GLib.idle_add(self._render)

    def _switch(self, page, context):
        restore = None
        if self.page == "profiles":
            self.pages["profiles"].remember_focus()
        if context:
            focus = self.window.get_focus()
            if focus and focus.is_ancestor(self.pages["home"].root):
                self._origin = focus.weak_ref()
            self.pages[page].navigate(context)
        elif self.back.get_visible():
            self.pages[self.page].navigate({})
            if page == "home" and self._origin:
                restore = self._origin()
            self._origin = None
            self.back.set_visible(False)
        self.page = page
        self.tabs[page].set_active(True)
        self.stack.set_visible_child(self.pages[page].root)
        if context:
            self.back.set_visible(True)
            self.back.grab_focus()
        elif page == "profiles":
            self.pages["profiles"].restore_focus()
        return restore

    def _render(self, fresh=False):
        self._refresh = None
        if self.failed:
            return
        restore = None
        if self._request:
            request, self._request = self._request, None
            restore = self._switch(*request)
        # Let GTK choose focus before enabling Refresh on the first visit.
        # Visited pages must forget stale selections even while hidden.
        self._visited.add(self.page)
        for name, page in self.pages.items():
            if name == self.page or (fresh and name in self._visited):
                page.update(self.frame)
        if restore and restore.get_mapped() and restore.is_sensitive():
            restore.grab_focus()

    def send(self, request):
        favorite = request["op"] == "favorite"
        if self.failed or (favorite and (self.saving or not self.frame or not self.frame["editable"])):
            return False
        if not self._send(request):
            return False
        if favorite:
            self.saving = True
            self.subtitle.set_text(self.tr("Saving favorites…"))
            self.refresh()
        return True

    def update(self, frame):
        if self.frame and self.frame["saves"] != frame["saves"] and frame["save_error"] is not None:
            self.notices.root.get_vadjustment().set_value(0)
        self.frame = frame
        self.action_error = None
        self.dialogs.update_restart()
        if self.demo:
            self.menu.update(frame)
        if not self.saving:
            self.subtitle.set_text(frame["status_text"])
            self.subtitle.set_tooltip_text(frame["status_detail"])
        self._warnings()
        if self._refresh:
            GLib.source_remove(self._refresh)
        self._render(fresh=True)

    def action_failed(self, error):
        self.action_error = error
        if self.demo and self.frame:
            self.menu.update(self.frame)
        self._warnings()
        self.refresh()

    def fail(self, error):
        self.failed = error or self.tr("Lost or incompatible panel session")
        self.saving = False
        self.preferences.pending = None
        self.preferences.editable = False
        self.dialogs.set_restarting(False)
        self.dialogs.sync()
        self.back.set_sensitive(False)
        self.subtitle.set_text("")
        self._warnings()
        self.stack.set_sensitive(False)
        for tab in self.tabs.values():
            tab.set_sensitive(False)
        if self.demo:
            self.menu.set_sensitive(False)


def _application():
    display = Gdk.Display.get_default()
    if hasattr(display, "set_program_class"):
        # GdkX11 exposes this as a static function taking the display.
        type(display).set_program_class(display, APP_ID)
    application = Adw.Application(application_id=APP_ID, flags=Gio.ApplicationFlags.NON_UNIQUE)
    application.register(None)
    theme = Gtk.IconTheme.get_for_display(display)
    theme.set_search_path([str(Path(__file__).with_name("icons")), *theme.get_search_path()])
    Gtk.Window.set_default_icon_name(APP_ID)
    return application


def run(demo=False, writer=None, settings=None):
    GLib.set_prgname(APP_ID)
    GLib.set_application_name("Volume Scout")
    settings = settings or defaults()
    lang = settings["lang"]
    if not Gtk.init_check() or not Gdk.Display.get_default():
        print(Translator(lang)("Cannot open the display."), file=sys.stderr)
        return 1
    application = _application()
    panel = Panel(application, lang, demo, lambda request: session.send(request), settings)
    failed = False

    def abort(*exc):
        nonlocal failed
        failed = True
        sys.__excepthook__(*exc)
        application.quit()

    # Uncaught exceptions in PyGObject callbacks normally only print a
    # traceback, leaving a stalled window and backend running indefinitely.
    previous = sys.excepthook
    sys.excepthook = abort
    try:
        def deliver(request, reply):
            GLib.idle_add(session.receive, request, reply)

        if writer is None:
            writer = sys.stdout.buffer
        channel = Channel(sys.stdin.buffer, writer, deliver, lang=lang, demo=demo)
        session = Session(panel, channel)
        panel.window.connect("close-request", session.close)
        def activate(_):
            panel.window.present()
            session.poll()

        application.connect("activate", activate)
        timer = GLib.timeout_add(40, session.poll)
        result = application.run([])
        GLib.source_remove(timer)
        return 1 if failed else result
    finally:
        sys.excepthook = previous
