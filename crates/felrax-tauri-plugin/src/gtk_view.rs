//! Gtk view handling for the Tauri plugin.

use anyhow::{Result, anyhow};
use gtk::gdk::prelude::DisplayExtManual;
use gtk::{
    gdk,
    glib::translate::ToGlibPtr,
    prelude::{BinExt, Cast, ContainerExt, OverlayExt, WidgetExt, WidgetExtManual},
};
use std::{cell::RefCell, collections::HashMap, ffi::c_void, ptr::NonNull};
use tauri::{Window, Wry};
use wgpu::rwh::{
    RawDisplayHandle, RawWindowHandle, WaylandDisplayHandle, WaylandWindowHandle,
    XlibDisplayHandle, XlibWindowHandle,
};

thread_local! {
    static MAP_VIEWS: RefCell<HashMap<String, gtk::DrawingArea>> = RefCell::default();
}

pub(crate) struct EmbeddedMapView {
    pub area: gtk::DrawingArea,
}

impl EmbeddedMapView {
    pub fn install(host: &Window<Wry>, label: &str, top_inset: f32) -> Result<Self> {
        let native_window = host.gtk_window()?;
        let existing_child = native_window
            .child()
            .ok_or_else(|| anyhow!("The host window has no GTK content widget"))?;

        let overlay = gtk::Overlay::new();
        let area = gtk::DrawingArea::new();
        area.set_widget_name("felrax-native-map");
        area.set_has_window(true);
        area.set_app_paintable(true);
        area.set_can_focus(true);
        area.set_hexpand(true);
        area.set_vexpand(true);
        area.set_halign(gtk::Align::Fill);
        area.set_valign(gtk::Align::Fill);
        area.set_margin_top(top_inset.ceil().max(0.0) as i32);
        area.set_no_show_all(true);
        area.set_events(
            gdk::EventMask::POINTER_MOTION_MASK
                | gdk::EventMask::BUTTON_MOTION_MASK
                | gdk::EventMask::BUTTON1_MOTION_MASK
                | gdk::EventMask::BUTTON2_MOTION_MASK
                | gdk::EventMask::BUTTON3_MOTION_MASK
                | gdk::EventMask::BUTTON_PRESS_MASK
                | gdk::EventMask::BUTTON_RELEASE_MASK
                | gdk::EventMask::SCROLL_MASK
                | gdk::EventMask::SMOOTH_SCROLL_MASK
                | gdk::EventMask::LEAVE_NOTIFY_MASK
                | gdk::EventMask::KEY_PRESS_MASK
                | gdk::EventMask::KEY_RELEASE_MASK
                | gdk::EventMask::FOCUS_CHANGE_MASK
                | gdk::EventMask::TOUCH_MASK,
        );
        if let Some(visual) = gtk::prelude::GtkWindowExt::screen(&native_window)
            .and_then(|screen| screen.rgba_visual())
        {
            area.set_visual(Some(&visual));
        }
        area.connect_draw(|_, _| gtk::glib::Propagation::Stop);
        area.connect_button_press_event(|area, _| {
            area.grab_focus();
            gtk::glib::Propagation::Proceed
        });
        native_window.remove(&existing_child);
        overlay.add(&existing_child);
        overlay.add_overlay(&area);
        overlay.set_overlay_pass_through(&area, false);
        native_window.add(&overlay);
        native_window.realize();
        overlay.realize();
        area.realize();
        native_window.queue_resize();

        MAP_VIEWS.with(|views| {
            views.borrow_mut().insert(label.to_owned(), area.clone());
        });

        Ok(Self { area })
    }

    pub fn set_visible(label: &str, visible: bool) {
        MAP_VIEWS.with(|views| {
            if let Some(area) = views.borrow().get(label) {
                area.set_visible(visible);
                if visible {
                    area.grab_focus();
                    area.queue_draw();
                }
            }
        });
    }
}

pub(crate) fn raw_handles(area: &gtk::DrawingArea) -> Result<(RawDisplayHandle, RawWindowHandle)> {
    let window = area
        .window()
        .ok_or_else(|| anyhow!("Felrax GTK map surface is not realized"))?;
    let display = window.display();
    let screen = window.screen();

    match display.backend() {
        gdk::Backend::X11 => {
            let display = display
                .downcast::<gdkx11::X11Display>()
                .map_err(|_| anyhow!("Felrax GTK X11 display could not be accessed"))?;
            let window = window
                .downcast::<gdkx11::X11Window>()
                .map_err(|_| anyhow!("Felrax GTK X11 window could not be accessed"))?;
            let xdisplay =
                unsafe { gdkx11::ffi::gdk_x11_display_get_xdisplay(display.to_glib_none().0) };
            let display = NonNull::new(xdisplay.cast::<c_void>())
                .ok_or_else(|| anyhow!("Felrax GTK X11 display is null"))?;
            let screen = screen
                .downcast::<gdkx11::X11Screen>()
                .map_err(|_| anyhow!("Felrax GTK X11 screen could not be accessed"))?
                .screen_number();
            let raw_display = RawDisplayHandle::Xlib(XlibDisplayHandle::new(Some(display), screen));
            let raw_window = RawWindowHandle::Xlib(XlibWindowHandle::new(window.xid()));
            Ok((raw_display, raw_window))
        }
        gdk::Backend::Wayland => {
            let raw_display_ptr: *mut gdk::ffi::GdkDisplay = display.to_glib_none().0;
            let raw_window_ptr: *mut gdk::ffi::GdkWindow = window.to_glib_none().0;
            let display_ptr: *mut gdk_wayland_sys::GdkWaylandDisplay = raw_display_ptr.cast();
            let window_ptr: *mut gdk_wayland_sys::GdkWaylandWindow = raw_window_ptr.cast();
            let wayland_display =
                unsafe { gdk_wayland_sys::gdk_wayland_display_get_wl_display(display_ptr) };
            let wayland_surface =
                unsafe { gdk_wayland_sys::gdk_wayland_window_get_wl_surface(window_ptr) };
            let display = NonNull::new(wayland_display.cast::<c_void>())
                .ok_or_else(|| anyhow!("Felrax GTK Wayland display is null"))?;
            let surface = NonNull::new(wayland_surface.cast::<c_void>())
                .ok_or_else(|| anyhow!("Felrax GTK Wayland surface is null"))?;
            Ok((
                RawDisplayHandle::Wayland(WaylandDisplayHandle::new(display)),
                RawWindowHandle::Wayland(WaylandWindowHandle::new(surface)),
            ))
        }
        backend => Err(anyhow!(
            "Unsupported GTK display backend for Felrax map: {backend:?}"
        )),
    }
}
