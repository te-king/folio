//! Data-only document loading, native mark, retained DOM operations and CPU export.
use anyrender::{ImageRenderer, PaintScene};
use anyrender_vello_cpu::VelloCpuImageRenderer;
use blitz_dom::{BaseDocument, DocumentConfig, NodeId};
use blitz_html::{HtmlDocument, HtmlProvider};
use blitz_traits::{
    net::DataUriNetProvider,
    shell::{ColorScheme, Viewport},
};
use std::sync::Arc;
/// A native node sized by CSS. The HTML export has an inline SVG fallback.
struct Mark;
impl blitz_dom::Widget for Mark {
    fn paint(
        &mut self,
        _: &mut dyn anyrender::RenderContext,
        _: &blitz_dom::node::ComputedStyles,
        w: u32,
        h: u32,
        _: f64,
    ) -> anyrender::Scene {
        let mut scene = anyrender::Scene::new();
        let transform = kurbo::Affine::scale_non_uniform(w as f64 / 24., h as f64 / 24.);
        let path = kurbo::BezPath::from_svg(crate::widgets::BIRD).expect("static bird path");
        scene.fill(
            peniko::Fill::NonZero,
            transform,
            peniko::Color::from_rgb8(255, 111, 91),
            None,
            &path,
            Default::default(),
        );
        scene
    }
}
pub fn attach(doc: &mut BaseDocument) {
    if let Some(id) = doc.get_element_by_id("bird") {
        let mut m = doc.mutate();
        m.remove_and_drop_all_children(id);
        m.set_custom_widget(id, Box::new(Mark));
    }
}
pub fn parse(page: &str, w: u32, h: u32) -> HtmlDocument {
    let mut doc = HtmlDocument::from_html(
        page,
        DocumentConfig {
            viewport: Some(Viewport::new(w, h, 1., ColorScheme::Light)),
            html_parser_provider: Some(Arc::new(HtmlProvider)),
            net_provider: Some(DataUriNetProvider::shared(None)),
            ..Default::default()
        },
    );
    attach(&mut doc);
    doc
}
pub fn render(doc: &mut BaseDocument, w: u32, h: u32) -> Vec<u8> {
    doc.resolve_at_time_origin();
    let mut renderer = VelloCpuImageRenderer::new(w, h);
    let mut pixels = vec![0; w as usize * h as usize * 4];
    renderer.render(
        |scene| blitz_paint::paint_scene(scene, doc, 1., w, h, 0, 0),
        &mut pixels,
    );
    pixels
}
use blitz_dom::{LocalName, QualName};
use blitz_html::DocumentHtmlParser;
use maud::Markup;

pub fn child(dom: &BaseDocument, root: NodeId, selector: &str) -> NodeId {
    dom.query_selector_in(root, selector)
        .unwrap()
        .expect("missing template mount")
}

pub fn append(dom: &mut BaseDocument, parent: NodeId, html: &Markup) -> NodeId {
    let mut m = dom.mutate();
    DocumentHtmlParser::parse_inner_html_into_mutator(&mut m, parent, &html.0);
    m.last_child_id(parent).expect("single-root fragment")
}

// Walk left to right. Earlier siblings are already in their final positions.
pub fn place(dom: &mut BaseDocument, parent: NodeId, index: usize, node: NodeId) -> bool {
    let anchor = dom.get_node(parent).unwrap().children[index];
    if node == anchor {
        return false;
    }
    dom.mutate().insert_nodes_before(anchor, &[node]);
    true
}

pub fn attr(dom: &mut BaseDocument, node: NodeId, key: &'static str, value: &str) {
    let name = QualName::new(None, Default::default(), LocalName::from(key));
    dom.mutate().set_attribute(node, name, value);
}

/// Match each occurrence once. Multiple expressions can legitimately
/// produce identical output, and keep doing so as their values change.
/// Keep a form intact even when another block moves in front of it.
pub fn patch_children<T: PartialEq>(
    dom: &mut BaseDocument,
    parent: NodeId,
    old: &[T],
    new: &[T],
    html: impl Fn(&T) -> Markup,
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
        let node = node.unwrap_or_else(|| append(dom, parent, &html(item)));
        place(dom, parent, i, node);
    }
}
