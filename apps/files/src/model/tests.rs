use super::*;

#[test]
fn bounded_feeds_match_a_full_stable_sort() -> Result<()> {
    let mut browser = Browser::new(Source::Demo)?;
    browser.entries = (0..240)
        .map(|i| {
            let name = format!("{} {i}", if i % 3 == 0 { "Étude" } else { "Image" });
            Entry {
                path: name.clone().into(),
                name,
                kind: match i % 5 {
                    0 => Kind::Folder,
                    1 | 2 => Kind::Image,
                    _ => Kind::Text,
                },
                bytes: (i * 17) % 13,
                modified: 0,
            }
        })
        .collect();
    for query in ["", "éTUDE", "IMAGE", "missing", "9"] {
        browser.set_query(query.to_owned());
        assert!(browser.matches.get().is_none());
        let metric = browser.feed(Feed::Largest, 0);
        assert!(metric.ids.is_empty());
        assert!(browser.matches().largest.get().is_none());
        for feed in [Feed::Entries, Feed::Folders, Feed::Images, Feed::Largest] {
            let mut expected: Vec<_> = browser
                .entries()
                .iter()
                .enumerate()
                .filter(|(_, e)| {
                    e.matches_feed(feed) && e.name.to_lowercase().contains(&query.to_lowercase())
                })
                .map(|(id, _)| id)
                .collect();
            if feed == Feed::Largest {
                expected.sort_by_key(|&i| Reverse(browser.entries()[i].bytes));
                assert_eq!(metric.count, expected.len());
            }
            for limit in [0, 1, 5, MAX_ROWS, 2] {
                let rows = browser.feed(feed, limit);
                assert_eq!(rows.count, expected.len());
                assert_eq!(rows.ids, &expected[..limit.min(expected.len())]);
            }
        }
        browser.set_query(query.to_owned());
        assert!(
            browser.matches().largest.get().is_some(),
            "unchanged query invalidated the ranking"
        );
    }
    Ok(())
}

/// Compare the next frame after a query change with an unchanged redraw.
/// Both queries match every entry, keeping the displayed rows identical.
#[test]
#[ignore = "release timing experiment with 100,000 in-memory entries"]
fn large_folder_redraws() -> Result<()> {
    use folio_ui::{App, Canvas};
    use std::time::{Duration, Instant};

    fn draw(app: &mut crate::Files, canvas: &mut Canvas) -> Duration {
        let start = Instant::now();
        canvas.clear();
        app.draw(canvas, 1280., 800.);
        std::hint::black_box(canvas);
        start.elapsed()
    }
    let mut app = crate::Files::new(crate::sheet::BASE, Source::Demo, true)?;
    app.data.entries = (0..100_000u64)
        .map(|i| Entry {
            path: format!("{i}.txt").into(),
            name: format!("File {i}.txt"),
            kind: Kind::Text,
            bytes: (i * 783_721) % 1_000_003,
            modified: 0,
        })
        .collect();
    app.data.view = View::List;
    app.data.selection = None;
    app.patch(crate::sheet::LARGEST)?;
    let mut canvas = Canvas::default();
    let mut warm = Vec::new();
    let mut changed = Vec::new();
    for i in 0..25 {
        app.data
            .set_query(if i % 2 == 0 { "file" } else { "ile" }.to_owned());
        let rebuild = draw(&mut app, &mut canvas);
        let redraw = draw(&mut app, &mut canvas);
        if i >= 4 {
            changed.push(rebuild);
            warm.push(redraw);
        }
    }
    changed.sort_unstable();
    warm.sort_unstable();
    eprintln!(
        "100k files with Largest, median of 21 draws. Query change {:?}, warm {:?}",
        changed[10], warm[10]
    );
    Ok(())
}
