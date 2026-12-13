use objc2_core_foundation::{CGPoint, CGRect};
use tracing::trace;

use super::super::{Changes, Presentation, Reactor};
use crate::actor::app::WindowId;
use crate::actor::drag::{DragKind, DragSource, MouseButton, ResizeTile, SharedEdge};
use crate::layout_engine::LayoutEngine;
use crate::layout_engine::systems::{LayoutSystem, WindowQuery};
use crate::model::WindowStore;
use crate::sys::geometry::{Round, SameAs};
use crate::sys::screen::SpaceId;

pub fn build_drag_scene(
    windows: &WindowStore,
    layout: &LayoutEngine,
    source: crate::actor::app::WindowId,
    space: SpaceId,
) -> crate::actor::drag::DragScene {
    crate::actor::drag::DragScene {
        action_override: layout.drop_action_override(space),
        source_neighbors: layout.source_move_neighbors(space, source),
        targets: layout
            .drop_scene_windows(space, source)
            .into_iter()
            .filter(|window| *window != source)
            .filter_map(|window| {
                Some(crate::actor::drag::DragSceneTarget {
                    window,
                    space,
                    frame: windows.window(window)?.frame_monotonic,
                })
            })
            .collect(),
    }
}

impl Reactor {
    fn resize_tiles(&self) -> Vec<ResizeTile> {
        let settings = self.config.settings.drag_drop;
        if !settings.enabled
            || !settings.shared_edge_resize
            || self.refreshes_blocked()
            || self.is_mission_control_active()
        {
            return Vec::new();
        }
        let engine = &self.layout_manager.layout_engine;
        let mut tiles = Vec::new();
        for space in self.iter_active_spaces() {
            if !engine.supports_resize_preview(space) {
                continue;
            }
            let Some((workspace, layout)) = engine.workspaces().active_layout_for_space(space)
            else {
                continue;
            };
            let system = &engine.workspaces()[workspace].layout_system;
            if system.has_any_fullscreen_node(layout) {
                continue;
            }
            let display =
                self.space_state.screen_by_space(space).and_then(|s| s.display_uuid_opt());
            let gaps = self.config.settings.layout.gaps.effective_for_display(display).inner;
            for window in system.windows(layout, WindowQuery::Visible) {
                let Some(state) = self.windows.window(window) else {
                    continue;
                };
                if state.info.is_resizable
                    && !state.info.is_minimized
                    && self.windows.can_place_window(window)
                    && !engine.is_window_floating(window)
                    && !self.windows.record(window).is_some_and(|r| r.pending_transfer().is_some())
                    && let Some(id) = state.info.sys_id
                {
                    tiles.push(ResizeTile {
                        gaps: objc2_core_foundation::CGSize::new(gaps.horizontal, gaps.vertical),
                        id,
                        space,
                        frame: state.frame_monotonic,
                    });
                }
            }
        }
        tiles
    }

    pub(in crate::actor::reactor) fn sync_resize_tiles(&mut self) {
        let Some(tx) = &self.channels.input_tx else { return };
        if self.is_in_drag() {
            return;
        }
        let tiles = self.resize_tiles();
        if self.drag_manager.resize_tiles != tiles {
            self.drag_manager.resize_tiles = tiles.clone();
            tx.send(crate::actor::input::Request::ResizeTiles(tiles));
        }
    }

    pub(in crate::actor::reactor) fn begin_shared_edge_resize(
        &mut self,
        edge: SharedEdge,
        point: CGPoint,
    ) {
        // Check the snapshot again in case a workspace switch or a close raced the press.
        if SharedEdge::hit(&self.resize_tiles(), point) != Some(edge) {
            return;
        }
        let Some(window) = self.windows.tracked_window_id(edge.first.id) else {
            return;
        };
        let Some(other) = self.windows.tracked_window_id(edge.second.id) else {
            return;
        };
        if !self.can_start_drag(window) || !self.can_start_drag(other) {
            return;
        }
        let (Some(a), Some(b)) = (self.windows.window(window), self.windows.window(other)) else {
            return;
        };
        let action = edge.resize(&a.info, &b.info);
        let frame = edge.first.frame;
        let space = Some(edge.first.space);
        self.take_drag_authority(window, frame);
        self.drag_manager.actor.begin_modifier(
            DragSource {
                window,
                origin_frame: frame,
                last_frame: frame,
                origin_space: space,
                current_space: space,
                tiled: true,
            },
            MouseButton::Left,
            point,
            action,
        );
        self.drag_manager.sync_preview();
    }

    // AX resize notifications can trail the visible frame by several refreshes.
    // Read the grabbed window on the reactor, never in the input tap. Respect
    // app-enforced size limits instead of guessing the edge from the cursor.
    pub(in crate::actor::reactor) fn native_resize_frame(
        &self,
        window: WindowId,
    ) -> Option<CGRect> {
        let source = self.drag_manager.actor.source()?;
        let space = source.origin_space?;
        if source.window != window
            || self.drag_manager.actor.kind() != Some(DragKind::NativeResize)
            || !source.tiled
            || !self.is_space_active(space)
            || self.refreshes_blocked()
            || self.is_mission_control_active()
            || !self.windows.can_place_window(window)
            || !self.layout_manager.layout_engine.supports_resize_preview(space)
        {
            return None;
        }
        let id = self.windows.window(window)?.info.sys_id?;
        let frame = crate::sys::window_server::get_window_frame(id)?;
        (frame.origin.x.is_finite()
            && frame.origin.y.is_finite()
            && frame.size.width.is_finite()
            && frame.size.height.is_finite()
            && frame.size.width > 0.
            && frame.size.height > 0.)
            .then_some(frame)
    }

    pub(in crate::actor::reactor) fn sample_native_resize(&mut self, preview: bool) {
        let Some(source) = self.drag_manager.actor.source() else {
            return;
        };
        let Some(frame) = self.native_resize_frame(source.window) else {
            return;
        };
        if source.last_frame.same_as(frame) {
            return;
        }
        self.drag_manager.actor.update_native(source.window, frame);
        if let Some(state) = self.windows.window_mut(source.window) {
            state.frame_monotonic = frame;
        }
        if preview && let Some(space) = source.origin_space {
            self.preview_drag_resize(space);
        }
    }

    pub(in crate::actor::reactor) fn preview_drag_resize(&mut self, space: SpaceId) {
        let Some(source) = self.drag_manager.actor.source() else {
            return;
        };
        let Some(screen) = self.space_state.screen_by_space(space) else {
            return;
        };
        if !self.is_space_active(space) || self.refreshes_blocked() {
            return;
        }
        let Some(frames) = self.layout_manager.layout_engine.resize_preview(
            space,
            source.window,
            source.origin_frame,
            source.last_frame,
            screen.frame,
            screen.display_uuid_opt(),
            &self.config.settings.ui.stack_line,
        ) else {
            return;
        };
        for (window, frame) in frames {
            if window == source.window
                || !self.windows.can_place_window(window)
                || self.windows.record(window).is_some_and(|r| r.pending_transfer().is_some())
            {
                continue;
            }
            let Some(state) = self.windows.window(window) else {
                continue;
            };
            let target = frame.round();
            if state.frame_monotonic.same_as(target) {
                continue;
            }
            let interactive = state
                .info
                .sys_id
                .and_then(|id| self.window_tx_store.get(&id))
                .is_some_and(|write| write.is_interactive_resize());
            if !interactive {
                self.cancel_window_presentations(vec![window]);
            }
            // One pending sample per window, with no animation clock or AX readback.
            if self.write_window_frame(window, target, true, None)
                && let Some(state) = self.windows.window_mut(window)
            {
                state.frame_monotonic = target;
            }
        }
    }

    pub(in crate::actor::reactor) fn cancel_drag(&mut self, changes: &mut Changes) {
        let cancelled = self.drag_manager.actor.cancel();
        self.drag_manager.release_preview();
        let Some(cancelled) = cancelled else { return };
        let source = cancelled.source;
        if cancelled.kind.is_modifier() && !source.tiled && source.last_frame != source.origin_frame
        {
            self.write_window_frame(source.window, source.origin_frame, false, None);
        } else {
            changes.arrange(
                self.assigned_space_for_window_id(source.window).or(source.origin_space),
                Presentation::Animated,
            );
        }
    }

    pub(in crate::actor::reactor) fn finish_drag(
        &mut self,
        changes: &mut Changes,
        button: crate::actor::drag::MouseButton,
    ) {
        let kind = self.drag_manager.actor.kind();
        if kind == Some(DragKind::NativeResize) && self.drag_manager.actor.owns_button(button) {
            // The final native frame can land after the last pointer event.
            self.sample_native_resize(false);
        }
        let Some(commit) = self.drag_manager.actor.finish(button) else {
            return;
        };
        self.drag_manager.release_preview();
        if self.refreshes_blocked() {
            return;
        }
        let source = commit.source;
        let window = source.window;
        let Some(workspace) = self.windows.workspace_for_window(window) else {
            return;
        };
        let Some(owner) = self.assigned_space_for_window_id(window) else {
            return;
        };
        let modifier_resize = kind == Some(DragKind::ModifierResize);
        if modifier_resize && source.origin_frame.same_as(source.last_frame) {
            if let Some(server) = self.windows.window(window).and_then(|state| state.info.sys_id)
                && self
                    .window_tx_store
                    .get(&server)
                    .is_some_and(|write| write.is_interactive_resize())
            {
                // A drag that returned to its start still has an unacknowledged sample.
                self.write_window_frame(window, source.origin_frame, false, None);
                if source.tiled {
                    changes.arrange(Some(owner), Presentation::Animated);
                }
            }
            return;
        }
        changes.arrange(Some(owner), Presentation::Animated);

        if kind.is_some_and(|kind| !kind.is_move()) {
            let floating = self.layout_manager.layout_engine.is_window_floating(window);
            let mut frame = source.last_frame;
            if modifier_resize {
                // Present from the last drag sample until AX reads back the final frame.
                if let Some(state) = self.windows.window_mut(window) {
                    state.frame_monotonic = frame;
                }
                self.windows.clear_floating_display_geometry(window);
                if floating {
                    frame = frame.round();
                    // Finish with a reconciled write so app-adjusted sizes are read back.
                    self.write_window_frame(window, frame, false, None);
                }
            }
            if !floating
                && self.is_space_active(owner)
                && (modifier_resize
                    || self.layout_manager.layout_engine.supports_resize_preview(owner))
                && !source.origin_frame.same_as(source.last_frame)
            {
                self.reconcile_drag_resize(changes, window, source.origin_frame, source.last_frame);
            }
            if floating {
                self.layout_manager
                    .layout_engine
                    .store_floating_position(workspace, window, frame);
            }
            return;
        }

        let start = self.best_space_for_frame(&source.origin_frame);
        let landing = self.best_space_for_frame(&source.last_frame);
        // The pointer's display is where the drop lands; the frame can still be mostly on the
        // display the drag left. Only a drag with no pointer display falls back to the frame.
        let crossing = match source.current_space {
            Some(space) => Some(space).filter(|space| *space != owner),
            None => landing.filter(|space| Some(*space) != start),
        }
        .filter(|space| self.is_space_active(*space));
        let crossing = crossing.or_else(|| {
            // The last AX frame can lag mouse-up. Use a complete membership sample
            // only when current WindowServer membership corroborates its destination.
            if kind != Some(crate::actor::drag::DragKind::NativeMove)
                || !self.space_state.membership_complete
            {
                return None;
            }
            let wsid = self.windows.record(window)?.window_server_id()?;
            let space = *self.space_state.active_window_spaces.get(&wsid)?;
            (Some(space) != start
                && self.is_space_active(space)
                && crate::sys::window_server::window_spaces(wsid).as_slice() == [space])
            .then_some(space)
        });
        let space = crossing.unwrap_or(owner);
        let destination = if space == owner {
            workspace
        } else if let Some(id) = self.ensure_window_move_destination(changes, space) {
            id
        } else {
            self.request_window_transfer(changes, window, owner, None);
            self.request_space_snapshot();
            return;
        };

        // A target on the drop's display: within the owner's layout it is applied here; a
        // window crossing displays carries it into the relocation below.
        let target = commit.target.filter(|target| target.intent.space == space);
        let relocation_target = if space == owner {
            if let Some(target) = target
                && self.windows.contains_window(target.intent.window)
            {
                trace!(source=?window, target=?target.intent.window, action=?target.intent.action, "performing window drop");
                if self.layout_manager.layout_engine.apply_window_drop(
                    crate::layout_engine::WindowDropRequest {
                        source: window,
                        target: target.intent.window,
                        space,
                        action: target.intent.action,
                    },
                ) {
                    changes.space(space).layout_changed = true;
                    changes.drop_haptic = self.drag_manager.haptics_enabled;
                }
            }
            None
        } else {
            target.map(|target| (target.intent.window, target.intent.action))
        };

        if crossing.is_some() || landing == Some(space) {
            let floating = self.layout_manager.layout_engine.is_window_floating(window);
            let frame = floating.then(|| {
                self.space_state
                    .screen_by_space(space)
                    .filter(|_| landing != Some(space))
                    .map_or(source.last_frame, |screen| {
                        crate::sys::geometry::frame_on_display(
                            source.last_frame,
                            None,
                            screen.frame,
                            Default::default(),
                        )
                    })
            });
            if self.layout_manager.layout_engine.relocate_window_with_drop(
                &mut self.windows,
                &crate::layout_engine::WorkspaceDropRequest {
                    window,
                    workspace: destination,
                    target: relocation_target,
                    frame,
                },
            ) && space != owner
            {
                changes.move_between(owner, space, Presentation::Animated);
            }
        }
        // A completed drag has placement intent, not native membership. Use the
        // transfer fence for late snapshots and any queued modifier-frame writes.
        let owner = self.assigned_space_for_window_id(window).unwrap_or(owner);
        if crossing.is_some() || landing.is_some_and(|space| space != owner) {
            if landing == Some(owner)
                && self.layout_manager.layout_engine.is_window_floating(window)
            {
                self.send_transfer_frame(window, owner, Some(source.last_frame), true, None);
            } else {
                self.request_window_transfer(changes, window, owner, None);
            }
            self.request_space_snapshot();
        }
    }
}
