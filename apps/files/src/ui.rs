use crate::application::FilesAction as F;
use crate::model::{Browser, EntryId, Location, Place, View as FileView};
use folio_ui::{ask, dark, nav, tool};
/// Opening another window is a desktop command, so the caller supplies it.
pub fn toolbar(f: &Browser, new_window: impl std::fmt::Display) -> Markup {
    html! {

                (tool(F::Back,"Back","prev",false))
                (tool(F::Forward,"Forward","next",false))
                @if let Some(parent)=f.location.parent(){
                    button.parent data-action=(F::Parent){(parent.name())}
                    span.slash{"/"}
                }
                strong.path{(f.location.name())}
                div.spacer{}
                (tool(new_window,"New Files window","plus",false))
                (tool(F::SetView(FileView::Grid),"Grid","grid",f.view==FileView::Grid))
                (tool(F::SetView(FileView::List),"List","list",f.view==FileView::List))
    }
}
pub fn rail(f: &Browser) -> Markup {
    html! {

                @for (i,(place,glyph)) in [(Place::Recents,"recent"),(Place::Home,"home"),(Place::Documents,"paper"),(Place::Downloads,"download")].iter().enumerate(){
                    @if let Some(loc)=f.place(*place){(nav(F::Place(i),&loc.name(),glyph,f.location==loc))}
                }
                @if !f.pins.is_empty(){h3{"Pinned"}}
                @for (i,loc) in f.pins.iter().enumerate(){
                    @let selected=matches!((loc,&f.location),(Location::Dir(p),Location::Dir(d)) if d.starts_with(p));
                    @let glyph=match loc.name().as_str(){"Pictures"=>"pictures","Archive"=>"archive",_=>"files"};
                    (nav(F::Pin(i),&loc.name(),glyph,selected))
                }

    div.spacer{}
    (ask())
    }
}
use crate::storage::Kind;
use maud::{Markup, html};
pub fn file(kind: Kind) -> Markup {
    html! {svg class="artifact" width="120" height="110" viewBox="0 0 120 110" aria-hidden="true" {
        @if kind==Kind::Folder{
            path fill="#a4acf4" d="M7 25q0-12 12-12h27l16 10h40q11 0 11 12v46H7z"{}
            rect x="7" y="34" width="106" height="62" rx="11" fill="#b9c1fc" stroke="#d4d9ff"{}
        }@else{
            path fill="#f7f3eb" d="M21 13q0-8 8-8h49l21 20v72q0 8-8 8H29q-8 0-8-8z"{}
            path fill="#ded9ca" d="M78 5v20h21z"{}
            @if kind==Kind::Pdf{
                path fill="#d0d9c4" d="M21 73l18-4 60 16v12q0 8-8 8H29q-8 0-8-8z"{}
                path fill="#aaba9e" d="M21 94l55-21 23-1v25q0 8-8 8H29q-8 0-8-8z"{}
                path d="M46 58Q69 25 62 25C51 25 66 55 74 52S64 40 46 58" stroke="#ff7060" stroke-width="3" fill="none"{}
            }@else{
                path d="M36 33h24M36 44h49M36 55h49M36 66h44M36 77h31M36 88h19" stroke="#bcc4b1" stroke-width="4" stroke-linecap="round" fill="none"{}
            }
        }
    }}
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

impl Item {
    pub fn html(&self) -> Markup {
        html! {
            button.item.faded[self.dim].picked[self.picked] data-action=(F::Entry(self.id)) title=(self.name){
                div.art{
                    @if let Some(uri)=self.image.as_deref(){img src=(uri) alt=(self.name);}
                    @else{(file(self.kind))}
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

impl BrowserView {
    pub fn html(&self) -> Markup {
        html! {section.browser{
            div class=(self.class){
                @for item in &self.items { (item.html()) }
                @if let Some(text)=self.empty{p{(text)}}
            }
            (self.footer)
        }}
    }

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

pub struct Page<'a> {
    pub files: &'a Browser,
    pub previews: &'a crate::previews::Previews,
    pub ids: &'a [usize],
    pub page: usize,
    pub page_size: usize,
    pub busy: bool,
    pub highlight: Option<crate::model::Feed>,
}
pub fn view(s: Page<'_>) -> BrowserView {
    let f = s.files;
    let list = f.view == FileView::List;
    let count = f.visible().len();
    let pages = count.div_ceil(s.page_size);
    let items = s
        .ids
        .iter()
        .map(|&i| {
            let e = &f.entries()[i];
            let dim = s.highlight.is_some_and(|feed| !e.matches_feed(feed));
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
                button data-action=(F::Before) aria-label="Previous page"{(dark("prev"))}
                (s.page+1)" / "(pages)
                button data-action=(F::After) aria-label="Next page"{(dark("next"))}
            }
            div.spacer{}
            @if !list{
                button data-action=(F::Zoom(false)) aria-label="Smaller icons"{"−"}
                div.scale{i style=(format!("left:{}%",f.zoom*23)){}}
                button data-action=(F::Zoom(true)) aria-label="Larger icons"{"+"}
            }
            @if matches!(f.source,crate::storage::Source::Disk(_)){
                button data-action=(F::Refresh){"Refresh"}
            }
        }
    };
    BrowserView {
        class: format!(
            "collection {} zoom{}",
            if list { "rows" } else { "tiles" },
            f.zoom
        ),
        empty: (count == 0).then_some(if s.busy { "Loading…" } else { "No items" }),
        items,
        footer,
    }
}
