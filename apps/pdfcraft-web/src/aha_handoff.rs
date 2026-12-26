//! Tells the page when the editor takes input and when its first full frame is drawn.
//!
//! A Store page covers the editor with a startup panel until then. On a page without that panel
//! nothing here has any effect.

use std::cell::Cell;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Starting,
    Listening,
    Painted,
    Failed,
}

/// The startup panel a Store page adds.
pub(crate) const PANEL_ID: &str = "aha-startup";

thread_local! {
    static PHASE: Cell<Phase> = const { Cell::new(Phase::Starting) };
}

fn signal(value: &str) -> bool {
    web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.get_element_by_id(PANEL_ID))
        .is_some_and(|panel| panel.set_attribute("data-editor-phase", value).is_ok())
}

/// Call once with the runner's result: from here on the editor takes input.
pub(crate) fn started(ok: bool) {
    if PHASE.get() != Phase::Starting {
        return;
    }
    if ok && signal("listening") {
        PHASE.set(Phase::Listening);
    } else {
        failed();
    }
}

/// Startup stopped. No effect once the first frame was drawn.
pub(crate) fn failed() {
    if matches!(PHASE.get(), Phase::Starting | Phase::Listening) {
        PHASE.set(Phase::Failed);
        signal("failed");
    }
}

/// The renderer reached the last layer of a frame.
fn drawn() {
    if PHASE.get() == Phase::Listening && signal("painted") {
        PHASE.set(Phase::Painted);
    }
}

/// Adds the drawing signal on top of each pass until one was drawn. Call before the first pass.
pub(crate) fn install(ctx: &egui::Context) {
    ctx.on_end_pass(
        "aha-first-frame",
        Arc::new(|ui| {
            let ctx = ui.ctx();
            match PHASE.get() {
                Phase::Starting => ctx.request_repaint(),
                Phase::Listening => {
                    let rect = ctx.content_rect();
                    // A discarded pass is never drawn: only the renderer itself may report the frame.
                    if rect.is_positive() && !ctx.will_discard() {
                        let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("aha-first-frame"));
                        ctx.layer_painter(layer).add(egui::PaintCallback { rect, callback: Arc::new(eframe::egui_glow::CallbackFn::new(|_, _| drawn())) });
                    }
                    ctx.request_repaint();
                }
                Phase::Painted | Phase::Failed => {}
            }
        }),
    );
}

/// Whether this is the page of this very edition: a program of another channel or app does not start on it.
pub(crate) fn accepts_page() -> bool {
    web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.document_element())
        .and_then(|root| root.get_attribute("data-aha-id"))
        .as_deref()
        == Some(env!("AHA_STUDIO_ID"))
}
