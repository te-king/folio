//! Keep one DOM subtree per presented shell window. Only host-authored,
//! single-root Maud fragments go through the incremental HTML parser.
use super::{BaseDocument, Client, NodeId, attach, view};
use crate::document::{append, attr, child, patch_children, place};
use crate::{App, windows::Content};
fn patch_window(
    dom: &mut BaseDocument,
    node: NodeId,
    old: &view::Window,
    new: &view::Window,
) -> bool {
    let mut changed = false;
    if new.frame != old.frame {
        attr(
            dom,
            node,
            "style",
            &view::frame_style(new.frame.bounds, new.frame.z),
        );
        changed = true;
    }
    if new.class != old.class {
        attr(dom, node, "class", new.class);
        changed = true;
    }
    if new.title != old.title {
        attr(dom, node, "aria-label", &new.title);
        if !matches!(new.content, Content::Tool(_)) {
            let surface = child(dom, node, "folio-surface");
            attr(dom, surface, "aria-label", &new.title);
        }
        changed = true;
    }
    if new.header.0 != old.header.0 {
        let header = child(dom, node, "header");
        dom.mutate().set_inner_html(header, &new.header.0);
        changed = true;
    }
    if let (Some(before), Some(after)) = (&old.view, &new.view) {
        changed |= patch_app(dom, node, before, after);
    }
    let root = node;
    let mount = |dom: &BaseDocument, mode| {
        if mode == crate::state::Presentation::Inline {
            child(dom, root, ".surface-body")
        } else {
            root
        }
    };
    match (&old.panel, &new.panel) {
        (None, None) => {}
        (Some(_), None) => {
            let panel = child(dom, root, ".panel");
            dom.mutate().remove_and_drop_node(panel);
            changed = true;
        }
        (None, Some(panel)) => {
            let body = mount(dom, panel.presentation);
            append(dom, body, &panel.html());
            changed = true;
        }
        (Some(before), Some(after)) if before == after => {}
        (Some(before), Some(after)) if before.presentation != after.presentation => {
            let panel = child(dom, root, ".panel");
            dom.mutate().remove_and_drop_node(panel);
            let body = mount(dom, after.presentation);
            append(dom, body, &after.html());
            changed = true;
        }
        (Some(before), Some(after)) => {
            let panel = child(dom, root, ".panel");
            if before.anchor != after.anchor {
                attr(dom, panel, "class", &after.class());
            }
            if before.title != after.title {
                attr(dom, panel, "aria-label", &after.title);
            }
            patch_children(dom, panel, &before.blocks, &after.blocks, |block| {
                block.html()
            });
            changed = true;
        }
    }

    changed
}

fn patch_app(
    dom: &mut BaseDocument,
    root: NodeId,
    old: &view::AppView,
    new: &view::AppView,
) -> bool {
    let mut changed = false;
    if old.rail.0 != new.rail.0 {
        let rail = child(dom, root, ".rail");
        dom.mutate().set_inner_html(rail, &new.rail.0);
        changed = true;
    }
    if old.query.as_ref().map(|q| &q.0) != new.query.as_ref().map(|q| &q.0) {
        let surface = child(dom, root, "folio-surface");
        if old.query.is_some() {
            let query = child(dom, surface, ".query");
            dom.mutate().remove_and_drop_node(query);
        }
        if let Some(html) = &new.query {
            let query = append(dom, surface, html);
            place(dom, surface, 0, query);
        }
        changed = true;
    }
    let (a, b) = (&old.section, &new.section);
    if !a.same_page(b) {
        let body = child(dom, root, ".surface-body");
        let section = child(dom, body, "section");
        dom.mutate().remove_and_drop_node(section);
        let section = append(dom, body, &b.html());
        place(dom, body, 0, section);
        changed = true;
    } else if a.items != b.items {
        let collection = child(dom, root, ".collection");
        patch_children(dom, collection, &a.items, &b.items, |item| item.html());
        changed = true;
    }
    changed
}

impl Client {
    /// Pointer motion can update a single frame without building a scene.
    /// Advance the retained frame too, so cancellation can restore it.
    pub(super) fn apply_frame(&mut self, key: folio_shell::WindowId) {
        if let Some(frame) = self.state.windows.shell.frame(key)
            && let Some(window) = self.previous.windows.iter_mut().find(|w| w.frame.id == key)
            && window.frame != frame
        {
            let node = self.dom.get_element_by_id(&window.element()).unwrap();
            attr(
                &mut self.dom,
                node,
                "style",
                &view::frame_style(frame.bounds, frame.z),
            );
            window.frame = frame;
        }
    }

    pub(super) fn reconcile(&mut self, next: view::Scene) -> bool {
        let dom = &mut *self.dom;
        let previous = &self.previous;
        let mut changed = false;
        let main = dom.get_element_by_id("windows").unwrap();
        if previous.layout != next.layout {
            attr(dom, main, "class", next.layout);
            changed = true;
        }
        // Remove departed IDs first. A reopened app can immediately reuse
        // its public HTML id, but never its shell WindowId.
        for old in &previous.windows {
            if !next.windows.iter().any(|w| w.frame.id == old.frame.id) {
                let node = dom.get_element_by_id(&old.element()).unwrap();
                dom.mutate().remove_and_drop_node(node);
                changed = true;
            }
        }
        for (index, window) in next.windows.iter().enumerate() {
            let node = if let Some(old) = previous
                .windows
                .iter()
                .find(|w| w.frame.id == window.frame.id)
            {
                let node = dom.get_element_by_id(&old.element()).unwrap();
                changed |= patch_window(dom, node, old, window);
                node
            } else {
                let node = append(dom, main, &window.html());
                if let Content::Window(App::Guest(id)) = window.content
                    && let Some(session) = &self.session
                {
                    session.bind(dom, id);
                }
                changed = true;
                node
            };
            changed |= place(dom, main, index, node);
        }
        for ((name, fragment), (_, old)) in next.regions.iter().zip(&previous.regions) {
            if fragment.0 != old.0 {
                let id = dom.get_element_by_id(name).expect("static mount point");
                dom.mutate().set_inner_html(id, &fragment.0);
                if *name == "dock" {
                    attach(dom);
                }
                changed = true;
            }
        }
        if let Some((mount, list)) = &next.list
            && previous
                .list
                .as_ref()
                .is_none_or(|(old, before)| old != mount || before.0 != list.0)
        {
            let id = dom.get_element_by_id(mount).expect("open dialog");
            dom.mutate().set_inner_html(id, &list.0);
            changed = true;
        }
        self.previous = next;
        changed
    }
}
