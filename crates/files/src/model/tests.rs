use super::*;

#[test]
fn search_ignores_case_and_follows_the_query() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for name in ["Étude 1.txt", "Image 9.jpg", "image 10.jpg"] {
        std::fs::write(dir.path().join(name), "")?;
    }
    let mut browser = Browser::new(Source::open(dir.path())?)?;
    for (query, count) in [
        ("", 3),
        ("éTUDE", 1),
        ("IMAGE", 2),
        ("missing", 0),
        ("9", 1),
    ] {
        browser.set_query(query.to_owned());
        assert_eq!(browser.visible().len(), count, "{query}");
    }
    Ok(())
}
