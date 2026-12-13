//! A covered float is represented by a non-activating panel directly above
//! the covering tile. Only an explicit click asks the reactor to focus it.
use std::time::Duration;

use cgs::compositor::preview::{
    CaptureMode, CaptureResolution, PreviewCaptureSession, PreviewLayer, PreviewSource,
    SourceStatus,
};
use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSEvent, NSPanel, NSView, NSWindowCollectionBehavior,
    NSWindowOrderingMode, NSWindowStyleMask,
};
use objc2_core_foundation::{CGPoint, CGRect};

use super::{
    Command, CoordinateConverter, Event, ForwardedSpaceState, ReactorCommand, Sender, SpaceId,
    WindowId, reactor,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FloatingPreview {
    pub space: SpaceId,
    pub window: WindowId,
    pub server: u32,
    pub anchor: u32,
    pub frame: CGRect,
}

define_class!(
    #[unsafe(super(NSPanel))]
    #[thread_kind = MainThreadOnly]
    #[name = "RiftFloatingPanel"]
    struct Panel;
    impl Panel {
        #[unsafe(method(canBecomeKeyWindow))] fn key(&self) -> bool { false }
        #[unsafe(method(canBecomeMainWindow))] fn main(&self) -> bool { false }
    }
);

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "RiftFloatingPreview"]
    #[ivars = (reactor::Sender, WindowId)]
    struct Content;
    impl Content {
        #[unsafe(method(acceptsFirstMouse:))] fn first_mouse(&self, _: Option<&NSEvent>) -> bool { true }
        #[unsafe(method(mouseDownCanMoveWindow))] fn movable(&self) -> bool { false }
        #[unsafe(method(mouseDown:))] fn down(&self, _: &NSEvent) {
            let (tx, window) = self.ivars();
            // No fallback to a possibly reused native window number.
            tx.send(reactor::Event::Command(Command::Reactor(ReactorCommand::FocusWindow {
                window_id: (*window).into(),
                window_server_id: None,
            })));
        }
    }
);

struct Mirror {
    target: FloatingPreview,
    panel: Retained<Panel>,
    image: PreviewLayer,
}

impl Mirror {
    fn new(
        mtm: MainThreadMarker,
        target: FloatingPreview,
        bounds: CGRect,
        tx: &reactor::Sender,
    ) -> Self {
        let panel: Retained<Panel> = unsafe {
            msg_send![super(Panel::alloc(mtm).set_ivars(())), initWithContentRect: bounds,
                styleMask: NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
                backing: NSBackingStoreType::Buffered, defer: false]
        };
        unsafe { panel.setReleasedWhenClosed(false) };
        panel.setFloatingPanel(false);
        panel.setHidesOnDeactivate(false);
        panel.setOpaque(false);
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setHasShadow(true);
        panel.setAnimationBehavior(objc2_app_kit::NSWindowAnimationBehavior::None);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::IgnoresCycle | NSWindowCollectionBehavior::Transient,
        );
        let content: Retained<Content> = unsafe {
            msg_send![super(Content::alloc(mtm).set_ivars((tx.clone(), target.window))), initWithFrame: CGRect::new(CGPoint::ZERO, bounds.size)]
        };
        let image = PreviewLayer::new();
        image.layer().setMasksToBounds(true);
        image.layer().setCornerRadius(12.);
        content.setWantsLayer(true);
        // Keep AppKit's backing layer separate so drawing the view never
        // replaces the IOSurface being presented by the capture layer.
        use objc2_quartz_core::CAAutoresizingMask as Resize;
        image.layer().setFrame(content.bounds());
        image
            .layer()
            .setAutoresizingMask(Resize::LayerWidthSizable | Resize::LayerHeightSizable);
        if let Some(root) = content.layer() {
            root.addSublayer(image.layer());
        }
        panel.setContentView(Some(&content));
        Self { target, panel, image }
    }
}

impl Drop for Mirror {
    fn drop(&mut self) {
        self.panel.orderOut(None);
        self.image.clear();
    }
}

#[derive(Default)]
pub(super) struct Previews {
    session: Option<PreviewCaptureSession>,
    mirrors: Vec<Mirror>,
}

impl Previews {
    pub(super) fn clear(&mut self) {
        self.mirrors.clear();
        self.session = None;
    }

    pub(super) fn retain_spaces(&mut self, state: &ForwardedSpaceState) {
        if self.mirrors.iter().any(|m| {
            !state.active_spaces.contains(&m.target.space)
                || state.fullscreen_spaces.contains(&m.target.space)
        }) {
            self.clear();
        }
    }

    pub(super) fn update(
        &mut self,
        scene: Vec<FloatingPreview>,
        mtm: MainThreadMarker,
        converter: &CoordinateConverter,
        wake: &Sender,
        tx: &reactor::Sender,
    ) {
        let visible = scene
            .into_iter()
            .filter_map(|target| {
                let frame = converter.convert_rect(target.frame)?;
                (!frame.is_empty()
                    && frame.origin.x.is_finite()
                    && frame.origin.y.is_finite()
                    && frame.size.width.is_finite()
                    && frame.size.height.is_finite())
                .then_some((target, frame))
            })
            .collect::<Vec<_>>();
        if visible.is_empty() {
            self.clear();
            return;
        }
        if self.session.is_none() {
            let wake = wake.clone();
            let Ok(session) =
                PreviewCaptureSession::new(move || wake.send(Event::PumpFloatingPreviews))
            else {
                return;
            };
            self.session = Some(session);
        }
        let sources = visible
            .iter()
            .map(|(target, _)| PreviewSource {
                window_id: target.server,
                process_id: target.window.pid,
                mode: CaptureMode::Live,
                resolution: CaptureResolution::Native,
                priority: 0,
                frame_interval: Duration::from_secs_f64(1. / 30.),
            })
            .collect::<Vec<_>>();
        if let Err(error) = self.session.as_mut().unwrap().set_sources(&sources) {
            tracing::warn!(?error, "Cannot start floating previews");
            self.clear();
            return;
        }
        let mut old = std::mem::take(&mut self.mirrors);
        for (target, bounds) in visible {
            let mut mirror = old
                .iter()
                .position(|m| m.target.window == target.window && m.target.server == target.server)
                .map(|index| old.swap_remove(index))
                .unwrap_or_else(|| Mirror::new(mtm, target, bounds, tx));
            mirror.target = target;
            if mirror.panel.frame() != bounds {
                mirror.panel.setFrame_display(bounds, true);
            }
            self.mirrors.push(mirror);
        }
        self.order();
    }

    fn order(&self) {
        // Front to back, always relative to the same tile. Leave unrelated
        // panels, sheets, and real floats in front of that tile untouched.
        for mirror in &self.mirrors {
            if mirror.image.has_frame() {
                mirror.panel.orderWindow_relativeTo(
                    NSWindowOrderingMode::Above,
                    mirror.target.anchor as isize,
                );
            }
        }
    }

    pub(super) fn pump(&mut self) {
        let Some(session) = &mut self.session else { return };
        if let Err(error) = session.pump() {
            tracing::warn!(?error, "Cannot update floating previews");
            self.clear();
            return;
        }
        let mut reveal = false;
        for mirror in &mut self.mirrors {
            if matches!(
                session.source_status(mirror.target.server),
                Some(SourceStatus::Blank | SourceStatus::Stopped | SourceStatus::Failed(_))
            ) {
                if mirror.image.has_frame() {
                    mirror.panel.orderOut(None);
                    mirror.image.clear();
                }
                continue;
            }
            if let Some(frame) = session.captured_frame(mirror.target.server)
                && frame.process_id() == mirror.target.window.pid
            {
                let first = !mirror.image.has_frame();
                reveal |= mirror.image.set_surface_frame(&frame) && first;
            }
        }
        // Until the first successful frame, there is no panel to intercept clicks.
        if reveal {
            self.order();
        }
    }
}
