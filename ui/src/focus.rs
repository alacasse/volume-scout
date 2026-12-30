//! Preserve the user's place across temporary unmaps and layout changes.
use adw::prelude::*;
use std::{cell::Cell, rc::Rc};

pub(crate) fn selection_bounds(target: &impl IsA<gtk::Widget>) -> Option<(i32, i32)> {
    target
        .as_ref()
        .downcast_ref::<gtk::Label>()?
        .selection_bounds()
}

fn viewports(target: &gtk::Widget) -> impl Iterator<Item = gtk::Viewport> {
    std::iter::successors(target.parent(), WidgetExt::parent)
        .filter_map(|parent| parent.downcast().ok())
}

pub(crate) fn reveal_focus(target: &impl IsA<gtk::Widget>) {
    let target = target.as_ref();
    // An inner scroll is not reflected in the outer bounds until allocation.
    let mut moved = 0.0;
    for viewport in viewports(target) {
        let (Some(bounds), Some(scroll)) =
            (target.compute_bounds(&viewport), viewport.vadjustment())
        else {
            continue;
        };
        let old = scroll.value();
        let top = old + f64::from(bounds.y()) - moved;
        let bottom = top + f64::from(bounds.height());
        if top < old {
            scroll.set_value(top);
        } else if bottom > old + scroll.page_size() {
            scroll.set_value(bottom - scroll.page_size());
        }
        moved += scroll.value() - old;
    }
}

pub(crate) fn restore_focus(target: &impl IsA<gtk::Widget>, selection: Option<(i32, i32)>) {
    let target = target.as_ref();
    let Some(root) = target.root() else { return };
    // Reparenting must not undo a manual scroll away from the focused item.
    let scrolling: Vec<_> = viewports(target)
        .filter(gtk::Viewport::is_scroll_to_focus)
        .collect();
    for viewport in &scrolling {
        viewport.set_scroll_to_focus(false);
    }
    if let Some(text) = target.downcast_ref::<gtk::Text>() {
        text.grab_focus_without_selecting();
    } else if let Some(label) = target.downcast_ref::<gtk::Label>() {
        root.set_focus(Some(target));
        if let Some((start, end)) = selection {
            label.select_region(start, end);
        }
    } else {
        target.grab_focus();
    }
    for viewport in scrolling {
        viewport.set_scroll_to_focus(true);
    }
}

fn focused(page: &adw::BreakpointBin) -> Option<gtk::Widget> {
    page.root()?
        .focus()
        .filter(|target| target.is_ancestor(page))
}

fn visible(target: &gtk::Widget, viewport: &gtk::Viewport) -> bool {
    target.compute_bounds(viewport).is_some_and(|bounds| {
        bounds.y() + bounds.height() > 0.0 && bounds.y() < viewport.height() as f32
    })
}

// Wait for both allocation and the idle that reparents controls. Two frame
// ticks alone can still precede a single idle when the main loop is busy.
fn after_layout(page: &adw::BreakpointBin, remaining: Rc<Cell<Option<u8>>>) {
    page.add_tick_callback(move |page, _| {
        let page = page.downgrade();
        let remaining = remaining.clone();
        glib::idle_add_local_once(move || {
            let Some(page) = page.upgrade() else { return };
            let left = remaining.get().unwrap_or_default().saturating_sub(1);
            remaining.set((left > 0).then_some(left));
            if left == 1
                && let Some(target) = focused(&page).filter(WidgetExt::is_mapped)
            {
                // The equivalent control can now be a different widget.
                reveal_focus(&target);
            }
            if left > 0 {
                after_layout(&page, remaining);
            }
        });
        glib::ControlFlow::Break
    });
}

fn track_resize(page: &adw::BreakpointBin, remaining: &Rc<Cell<Option<u8>>>) {
    if remaining.get().is_some_and(|count| count > 0) {
        remaining.set(Some(3));
        return;
    }
    let Some(target) = focused(page).filter(WidgetExt::is_mapped) else {
        return;
    };
    let mut ancestors = viewports(&target).peekable();
    if ancestors.peek().is_some() && ancestors.all(|viewport| visible(&target, &viewport)) {
        // A cancelled tick can still be queued. Reuse it.
        if remaining.replace(Some(3)).is_some() {
            return;
        }
        after_layout(page, remaining.clone());
    }
}

fn watch_surface(bin: &adw::BreakpointBin, remaining: Rc<Cell<Option<u8>>>) {
    // Observe the surface before the new allocation can hide the focus.
    let handlers = Rc::new(Cell::new(None));
    let connections = handlers.clone();
    bin.connect_realize(move |page| {
        let Some(surface) = page.native().and_then(|native| native.surface()) else {
            return;
        };
        let weak = page.downgrade();
        let remaining = remaining.clone();
        let resize = move |_: &gtk::gdk::Surface| {
            if let Some(page) = weak.upgrade() {
                track_resize(&page, &remaining);
            }
        };
        let width = surface.connect_width_notify(resize.clone());
        let height = surface.connect_height_notify(resize);
        connections.set(Some((surface, width, height)));
    });
    bin.connect_unrealize(move |_| {
        if let Some((surface, width, height)) = handlers.take() {
            surface.disconnect(width);
            surface.disconnect(height);
        }
    });
}

struct Saved {
    target: glib::WeakRef<gtk::Widget>,
    selection: Option<(i32, i32)>,
}

pub(crate) fn preserve_focus(bin: &adw::BreakpointBin, child: &impl IsA<gtk::Widget>) {
    let remaining = Rc::new(Cell::new(None));
    watch_surface(bin, remaining.clone());
    let pending = Rc::new(Cell::new(None::<Saved>));
    let saved = pending.clone();
    let content = child.as_ref().downgrade();
    bin.connect_current_breakpoint_notify(move |page| {
        // Ignore initial allocation and GTK's temporary fallback focus if
        // multiple breakpoints change before the first idle.
        if content.upgrade().is_none_or(|child| child.is_mapped()) {
            return;
        }
        saved.set(saved.take().or_else(|| {
            focused(page).map(|target| Saved {
                target: target.downgrade(),
                selection: selection_bounds(&target),
            })
        }));
    });
    let saved = pending.clone();
    child.as_ref().connect_map(move |widget| {
        let Some(target) = saved.take() else { return };
        // Put the heading back before the sort controls change shape. A
        // selected label must wait for GTK to finish dropping the old range.
        let priority = if target.selection.is_some() {
            glib::Priority::DEFAULT_IDLE
        } else {
            glib::Priority::HIGH_IDLE
        };
        saved.set(Some(target));
        let child = widget.downgrade();
        let saved = saved.clone();
        glib::idle_add_local_full(priority, move || {
            if child.upgrade().is_some_and(|child| child.is_mapped())
                && let Some(saved) = saved.take()
                && let Some(target) = saved.target.upgrade().filter(WidgetExt::is_mapped)
            {
                restore_focus(&target, saved.selection);
            }
            glib::ControlFlow::Break
        });
    });

    // Watch the root because the page content may still be unmapped.
    let cancel = move || {
        pending.take();
        if remaining.get().is_some() {
            remaining.set(Some(0));
        }
    };
    let keys = gtk::EventControllerKey::new();
    let keyboard = cancel.clone();
    keys.connect_key_pressed(move |_, _, _, _| {
        keyboard();
        glib::Propagation::Proceed
    });
    let click = gtk::GestureClick::new();
    click.set_button(0);
    let pointer = cancel.clone();
    click.connect_pressed(move |_, _, _, _| pointer());
    let wheel = gtk::EventControllerLegacy::new();
    let scroll = cancel.clone();
    wheel.connect_event(move |_, event| {
        if event.event_type() == gtk::gdk::EventType::Scroll {
            scroll();
        }
        glib::Propagation::Proceed
    });
    let controllers = [
        keys.upcast::<gtk::EventController>(),
        click.upcast(),
        wheel.upcast(),
    ];
    let watch = controllers.clone();
    bin.connect_map(move |page| {
        if let Some(root) = page.root() {
            for controller in &watch {
                controller.set_propagation_phase(gtk::PropagationPhase::Capture);
                root.add_controller(controller.clone());
            }
        }
    });
    bin.connect_unmap(move |_| {
        cancel();
        for controller in &controllers {
            if let Some(root) = controller.widget() {
                root.remove_controller(controller);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn present(window: &gtk::Window) {
        window.present();
        let context = glib::MainContext::default();
        let start = std::time::Instant::now();
        while !window.is_mapped() || window.height() == 0 {
            assert!(start.elapsed().as_secs() < 5, "window was not allocated");
            context.iteration(false);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        drain();
    }

    fn drain() {
        let context = glib::MainContext::default();
        while context.iteration(false) {}
    }

    #[test]
    #[ignore = "requires an isolated GTK display"]
    fn rapid_reflows_keep_first_selection_until_tab_or_click() {
        gtk::test_synced(|| {
            adw::init().unwrap();
            let window = gtk::Window::new();
            let page = adw::BreakpointBin::new();
            page.set_size_request(240, 100);
            let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
            let fallback = gtk::Button::with_label("Fallback");
            let key = gtk::Label::new(Some("Réglage Ardour — exact"));
            key.set_selectable(true);
            content.append(&fallback);
            content.append(&key);
            page.set_child(Some(&content));
            window.set_child(Some(&page));
            let controllers = window.observe_controllers();
            let existing: Vec<_> = controllers
                .iter::<glib::Object>()
                .flatten()
                .filter_map(|c| c.downcast::<gtk::EventController>().ok())
                .collect();
            preserve_focus(&page, &content);
            present(&window);
            let added: Vec<_> = controllers
                .iter::<glib::Object>()
                .flatten()
                .filter_map(|c| c.downcast::<gtk::EventController>().ok())
                .filter(|controller| {
                    !existing.contains(controller)
                        && controller.propagation_phase() == gtk::PropagationPhase::Capture
                })
                .collect();
            let keys = added
                .iter()
                .find_map(|c| c.downcast_ref::<gtk::EventControllerKey>())
                .unwrap();
            let click = added
                .iter()
                .find_map(|c| c.downcast_ref::<gtk::GestureClick>())
                .unwrap();

            // Drive the bin's signal order without depending on compositor
            // timing or the number of frames between resize events.
            let wait = || {
                let frame = glib::MainLoop::new(None, false);
                let done = frame.clone();
                glib::timeout_add_local_once(std::time::Duration::from_millis(90), move || {
                    done.quit()
                });
                frame.run();
            };
            wait();
            let reflow = || {
                content.unmap();
                page.notify("current-breakpoint");
                content.map();
                fallback.grab_focus();
            };
            for input in ["none", "tab", "click"] {
                restore_focus(&key, Some((1, 15)));
                wait();
                assert_eq!(selection_bounds(&key), Some((1, 15)));
                reflow();
                key.select_region(0, 0);
                reflow();
                assert_eq!(focused(&page), Some(fallback.clone().upcast()));
                match input {
                    "tab" => {
                        let consumed = keys.emit_by_name::<bool>(
                            "key-pressed",
                            &[&gtk::gdk::Key::Tab, &0u32, &gtk::gdk::ModifierType::empty()],
                        );
                        assert!(!consumed);
                    }
                    "click" => click.emit_by_name::<()>("pressed", &[&1i32, &4.0f64, &4.0f64]),
                    _ => {}
                }
                drain();
                wait();
                if input == "none" {
                    assert_eq!(focused(&page), Some(key.clone().upcast()));
                    assert_eq!(selection_bounds(&key), Some((1, 15)));
                } else {
                    assert_eq!(focused(&page), Some(fallback.clone().upcast()));
                }
            }
            window.destroy();
        });
    }

    #[test]
    #[ignore = "requires an isolated GTK display"]
    fn restoring_offscreen_selection_respects_manual_scroll() {
        gtk::test_synced(|| {
            adw::init().unwrap();
            let window = gtk::Window::new();
            window.set_default_size(300, 160);
            let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
            let key = gtk::Label::new(Some("Ardour playback key"));
            key.set_selectable(true);
            content.append(&key);
            let space = gtk::Box::new(gtk::Orientation::Vertical, 0);
            space.set_height_request(900);
            content.append(&space);
            let button = gtk::Button::with_label("Last");
            content.append(&button);
            let viewport = gtk::Viewport::builder()
                .child(&content)
                .scroll_to_focus(true)
                .build();
            let scroller = gtk::ScrolledWindow::builder().child(&viewport).build();
            window.set_child(Some(&scroller));
            present(&window);
            let position = scroller.vadjustment();
            assert!(position.page_size() > 0.0);
            restore_focus(&button, None);
            position.set_value(500.0);
            let frame = glib::MainLoop::new(None, false);
            let done = frame.clone();
            glib::timeout_add_local_once(std::time::Duration::from_millis(120), move || {
                done.quit()
            });
            frame.run();
            drain();
            assert!(position.value() > 0.0);
            let old = position.value();
            restore_focus(&key, Some((1, 10)));
            drain();
            assert_eq!(selection_bounds(&key), Some((1, 10)));
            assert_eq!(position.value(), old);
            assert!(viewport.is_scroll_to_focus());
            reveal_focus(&key);
            assert!(position.value() < old);
            window.destroy();
        });
    }
}
