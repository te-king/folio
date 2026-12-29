use folio_ui::*;
fn main() -> anyhow::Result<()> {
    let mut c = Canvas::default();
    let r = rect(0., 0., 456., 145.);
    c.gradient(
        r,
        0.,
        Point::ZERO,
        Point::new(456., 145.),
        &[rgb(0xa069aa), rgb(0x647adb)],
    );
    c.text(r, "Folio · Calendar", 32, true, rgb(0xffffff), true);
    snapshot(&c, 456, 145, "target/smoke.png".as_ref())
}
