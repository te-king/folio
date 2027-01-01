use super::*;
use crate::document::{parse, render};

pub(super) const WIDTH: u32 = 400;
pub(super) const HEIGHT: u32 = 300;
/// Black and white stripes, 4 pixels each, behind whatever is in the body.
const STYLE: &str = "<style>*{box-sizing:border-box}
html,body{margin:0;width:100%;height:100%}
body{background:repeating-linear-gradient(90deg,#000 0 4px,#fff 4px 8px)}
div{position:absolute;top:60px;width:160px;height:160px}
.glass{backdrop-filter:blur(8px);background:rgba(0,0,255,.2);border-radius:40px}</style>";

pub(super) fn record(body: &str) -> Scene {
    let mut doc = parse(&format!("{STYLE}{body}"), WIDTH, HEIGHT);
    doc.resolve_at_time_origin();
    let mut scene = Scene::new();
    blitz_paint::paint_scene(&mut scene, &mut doc, 1., WIDTH, HEIGHT, 0, 0);
    scene
}

fn paint(body: &str) -> Vec<u8> {
    render(
        &mut parse(&format!("{STYLE}{body}"), WIDTH, HEIGHT),
        WIDTH,
        HEIGHT,
    )
}

/// How much the red channel varies over two stripes that start here.
fn contrast(pixels: &[u8], x: usize, y: usize) -> u8 {
    let row = &pixels[(y * WIDTH as usize + x) * 4..][..16 * 4];
    let red = || row.iter().step_by(4);
    red().max().unwrap() - red().min().unwrap()
}

fn passes(body: &str) -> Vec<Pass> {
    split(record(body), WIDTH, HEIGHT, 1.)
}

#[test]
fn glass_blurs_only_inside_its_rounded_outline() {
    let pixels = paint("<div class=glass style='left:100px'></div>");
    assert!(contrast(&pixels, 170, 140) <= 2, "the middle is blurred");
    assert!(contrast(&pixels, 20, 140) > 200, "the page is not");
    assert!(contrast(&pixels, 100, 62) > 200, "nor outside the corner");
    // Half white, and then the tint.
    let middle = &pixels[(140 * WIDTH as usize + 180) * 4..][..4];
    for (value, expected) in middle.iter().zip([102, 102, 153, 255]) {
        assert!(value.abs_diff(expected) <= 3, "{middle:?}");
    }
}

#[test]
fn glass_shows_what_is_directly_behind_it() {
    let page = |red| {
        format!(
            "<div class=glass style='left:40px;background:{red}'></div>
             <div class=glass style='left:120px'></div>"
        )
    };
    let at = |pixels: &[u8], x: usize| pixels[(140 * WIDTH as usize + x) * 4 + 1];
    let (red, clear) = (paint(&page("#f00")), paint(&page("transparent")));
    assert!(at(&red, 140) < 10 && at(&clear, 140) > 90);
    assert_eq!(at(&red, 270), at(&clear, 270), "far from the window behind");
}

#[test]
fn only_overlapping_glass_needs_another_pass() {
    let pair = |x| {
        format!(
            "<div class=glass style='left:10px;box-shadow:0 0 30px #000'>One</div>
             <div class=glass style='left:{x}px'>Two</div>"
        )
    };
    let apart = passes(&pair(200));
    assert_eq!(apart.len(), 2);
    assert_eq!(apart[1].glass.len(), 2);
    assert_eq!(passes(&pair(100)).len(), 3);
    // Later passes draw only where they change something.
    let single = &passes("<div class=glass style='left:100px'></div>")[1];
    assert_eq!(single.area, Rect::new(100., 60., 260., 220.));
    assert_eq!(passes("<div>No glass</div>").len(), 1);
}

#[test]
fn layers_stay_balanced_when_a_page_is_split() {
    let nested = "<div style='left:50px;overflow:hidden'><div class=glass style='left:80px'>
        One<div class=glass style='top:20px;width:40px'>Two</div>Three</div></div>";
    let passes = passes(nested);
    assert_eq!(passes.len(), 3);
    for pass in &passes {
        let depth = pass.scene.commands.iter().fold(0, |depth, c| {
            let depth = match c {
                RenderCommand::PopLayer => depth - 1,
                RenderCommand::PushLayer(_)
                | RenderCommand::PushClipLayer(_)
                | RenderCommand::PushMaskLayer(_) => depth + 1,
                _ => depth,
            };
            assert!(depth >= 0);
            depth
        });
        assert_eq!(depth, 0);
    }
    // The outer clip also cuts off the glass.
    let pixels = paint(nested);
    assert!(contrast(&pixels, 150, 210) <= 30);
    assert!(contrast(&pixels, 220, 210) > 200);
}

#[test]
fn glass_in_a_faded_element_is_painted_without_blur() {
    let faded = "<div style='left:50px;opacity:.5'><div class=glass></div></div>";
    assert_eq!(passes(faded).len(), 1);
    assert!(contrast(&paint(faded), 110, 200) > 80);
}

#[test]
fn blur_grows_with_the_display_scale() {
    let blur = |scale| {
        let page = record("<div class=glass></div>");
        let glass = split(page, WIDTH, HEIGHT, scale)[1].glass[0];
        glass.deviation * glass.reduction as f32
    };
    assert_eq!((blur(1.), blur(2.)), (8., 16.));
}

#[test]
fn a_moving_copy_keeps_to_one_grid() {
    let at = |x: f64| Glass::new(0, Rect::new(x, 0., x + 300., 200.), 24.);
    assert_eq!(at(100.).reduction, 8);
    assert_eq!(at(100.).origin, at(101.).origin);
    for x in 0..20 {
        let (a, b) = (at(f64::from(x)), at(f64::from(x + 8)));
        assert_eq!(a.origin.0 + 1, b.origin.0);
        assert_eq!(a.size, b.size);
    }
}
