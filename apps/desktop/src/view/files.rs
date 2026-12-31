use super::*;
use folio_files::{model::EntryId, storage::Kind};
pub(super) fn cmd(id: EntryId) -> String {
    format!("entry:{}:{}", id.snapshot, id.index)
}
/// Scenes share the same encoded thumbnail until the cache changes.
#[derive(PartialEq)]
pub struct Item {
    pub id: EntryId,
    name: String,
    kind: Kind,
    image: Option<std::sync::Arc<str>>,
    dim: bool,
    picked: bool,
    details: Option<(String, String)>,
}

impl Render for Item {
    fn render(&self) -> Markup {
        html! {
            button.item.faded[self.dim].picked[self.picked] data-action=(cmd(self.id)) title=(self.name){
                div.art{
                    @if let Some(uri)=self.image.as_deref(){img src=(uri) alt=(self.name);}
                    @else{(icons::file(self.kind))}
                }
                span{(self.name)}
                @if let Some((date,size))=&self.details{small{(date)}small{(size)}}
            }
        }
    }
}

pub struct BrowserView {
    pub items: Vec<Item>,
    class: String,
    footer: Markup,
    empty: Option<&'static str>,
}

impl Render for BrowserView {
    fn render(&self) -> Markup {
        html! {section.browser{
            div class=(self.class){
                @for item in &self.items { (item) }
                @if let Some(text)=self.empty{p{(text)}}
            }
            (self.footer)
        }}
    }
}

impl BrowserView {
    /// Keep the scroll container for thumbnail, selection and highlight
    /// changes. A new page or listing starts at the top.
    pub fn same_page(&self, other: &Self) -> bool {
        self.class == other.class
            && self.empty == other.empty
            && self.footer.0 == other.footer.0
            && self
                .items
                .iter()
                .map(|item| item.id)
                .eq(other.items.iter().map(|item| item.id))
    }
}

pub(super) fn view(desktop: &Desktop, app: App) -> BrowserView {
    let s = desktop.browser(app);
    let f = &s.files;
    let highlight = desktop.layer(app).and_then(|l| l.panel.highlight);
    let list = f.view == FileView::List;
    let count = f.visible().len();
    let pages = count.div_ceil(s.page_size());
    let items = s
        .visible_ids()
        .iter()
        .map(|&i| {
            let e = &f.entries()[i];
            let dim =
                matches!(highlight, Some(folio_html::Feed::Files(feed)) if !e.matches_feed(crate::state::file_feed(feed)));
            Item {
                id: f.id(i),
                name: e.name.clone(),
                kind: e.kind,
                image: s.previews.get(&e.path).cloned(),
                picked: f.selection == Some(i),
                dim,
                details: list.then(|| (e.date(), e.size())),
            }
        })
        .collect();
    let footer = html! {
        footer{
            span{(count)@if count==1{" item"}@else{" items"}}
            @if pages>1{
                button data-action="before" aria-label="Previous page"{(dark("prev"))}
                (s.page+1)" / "(pages)
                button data-action="after" aria-label="Next page"{(dark("next"))}
            }
            div.spacer{}
            @if !list{
                button data-action="smaller" aria-label="Smaller icons"{"−"}
                div.scale{i style=(format!("left:{}%",f.zoom*23)){}}
                button data-action="larger" aria-label="Larger icons"{"+"}
            }
            @if matches!(f.source,folio_files::storage::Source::Disk(_)){
                button data-action="refresh"{"Refresh"}
            }
        }
    };
    BrowserView {
        class: format!(
            "collection {} zoom{}",
            if list { "rows" } else { "tiles" },
            f.zoom
        ),
        empty: (count == 0).then_some(if s.reads.busy() {
            "Loading…"
        } else {
            "No items"
        }),
        items,
        footer,
    }
}
