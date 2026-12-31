//! Keep one DOM subtree per presented shell window. Only host-authored,
//! single-root Maud fragments go through the incremental HTML parser.
use super::{BaseDocument, Client, NodeId, attach, view};
use blitz_dom::{LocalName, QualName};
use blitz_html::DocumentHtmlParser;
use maud::{Markup, Render};

fn child(dom: &BaseDocument, root: NodeId, selector: &str) -> NodeId {
    dom.query_selector_in(root, selector)
        .unwrap()
        .expect("missing template mount")
}

fn append(dom: &mut BaseDocument, parent: NodeId, html: &Markup) -> NodeId {
    #[cfg(debug_assertions)]
    let before = dom.get_node(parent).unwrap().children.len();
    DocumentHtmlParser::parse_inner_html_into_mutator(&mut dom.mutate(), parent, &html.0);
    let children = &dom.get_node(parent).unwrap().children;
    #[cfg(debug_assertions)]
    debug_assert_eq!(children.len(), before + 1, "expected one root per fragment");
    *children.last().expect("single-root fragment")
}

// Walk left to right. Earlier siblings are already in their final positions.
fn place(dom: &mut BaseDocument, parent: NodeId, index: usize, node: NodeId) -> bool {
    let anchor = dom.get_node(parent).unwrap().children[index];
    if node == anchor {
        return false;
    }
    dom.mutate().insert_nodes_before(anchor, &[node]);
    true
}

fn attr(dom: &mut BaseDocument, node: NodeId, key: &'static str, value: &str) {
    let name = QualName::new(None, Default::default(), LocalName::from(key));
    dom.mutate().set_attribute(node, name, value);
}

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
        if !matches!(new.surface, view::Surface::Tool(_)) {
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
    if let (view::Surface::Builtin(_, before), view::Surface::Builtin(_, after)) =
        (&old.surface, &new.surface)
    {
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
            append(dom, body, &panel.render());
            changed = true;
        }
        (Some(before), Some(after)) if before == after => {}
        (Some(before), Some(after)) if before.presentation != after.presentation => {
            let panel = child(dom, root, ".panel");
            dom.mutate().remove_and_drop_node(panel);
            let body = mount(dom, after.presentation);
            append(dom, body, &after.render());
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
            patch_children(dom, panel, &before.blocks, &after.blocks);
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
    match (&old.section, &new.section) {
        (view::Section::Calendar(a), view::Section::Calendar(b)) if a.0 == b.0 => {}
        (view::Section::Files(a), view::Section::Files(b)) if a.same_page(b) => {
            if a.items != b.items {
                let collection = child(dom, root, ".collection");
                patch_children(dom, collection, &a.items, &b.items);
                changed = true;
            }
        }
        _ => {
            let body = child(dom, root, ".surface-body");
            let section = child(dom, body, "section");
            dom.mutate().remove_and_drop_node(section);
            let section = append(dom, body, &new.section.render());
            place(dom, body, 0, section);
            changed = true;
        }
    }
    changed
}

/// Match each occurrence once. Multiple expressions can legitimately
/// produce identical output, and keep doing so as their values change.
/// Keep a form intact even when another block moves in front of it.
fn patch_children<T: PartialEq + Render>(
    dom: &mut BaseDocument,
    parent: NodeId,
    old: &[T],
    new: &[T],
) {
    let nodes = dom.get_node(parent).unwrap().children.clone();
    debug_assert_eq!(nodes.len(), old.len());
    let mut used = vec![false; old.len()];
    let retained: Vec<_> = new
        .iter()
        .map(|item| {
            let (i, _) = old
                .iter()
                .enumerate()
                .find(|(i, previous)| !used[*i] && *previous == item)?;
            used[i] = true;
            Some(nodes[i])
        })
        .collect();
    for (&node, keep) in nodes.iter().zip(used) {
        if !keep {
            dom.mutate().remove_and_drop_node(node);
        }
    }
    for (i, (node, item)) in retained.into_iter().zip(new).enumerate() {
        let node = node.unwrap_or_else(|| append(dom, parent, &item.render()));
        place(dom, parent, i, node);
    }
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
                let node = append(dom, main, &window.render());
                if let view::Surface::Native(id) = window.surface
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
                let focus = self.region_button(name);
                let dom = &mut *self.dom;
                let id = dom.get_element_by_id(name).expect("static mount point");
                dom.mutate().set_inner_html(id, &fragment.0);
                if *name == "dock" {
                    attach(dom);
                }
                if let Some(key) = focus
                    && let Some(button) = dom.get_element_by_id(&key)
                    && self.within(button, name)
                {
                    self.dom.set_focus_to(button);
                }
                changed = true;
            }
        }
        self.previous = next;
        changed
    }
}
