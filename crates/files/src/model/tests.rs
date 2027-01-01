use super::*;

#[test]
fn bounded_feeds_match_a_full_stable_sort() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut browser = Browser::new(Source::open(dir.path())?)?;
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
