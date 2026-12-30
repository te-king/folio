use super::*;
use folio_files::{
    model::EntryId,
    storage::{Entry, Kind},
};
pub(super) fn prepare(s: &mut Desktop) {
    let mut paths = s
        .visible_ids()
        .iter()
        .map(|&i| &s.files.entries()[i])
        .filter(|e| e.kind == Kind::Image)
        .map(|e| e.path.as_path())
        .collect::<Vec<_>>();
    if let Some(Dialog::File(id, _)) = s.dialog
        && let Some(e) = s.files.entry(id)
    {
        paths.push(&e.path);
    }
    s.previews.begin(&paths);
}
pub(super) fn cmd(id: EntryId) -> String {
    format!("entry:{}:{}", id.snapshot, id.index)
}
fn art(entry: &Entry, src: Option<&String>) -> Markup {
    html! {
        @if let Some(uri)=src{img src=(uri) alt=(entry.name);}
        @else{(icons::file(entry.kind))}
    }
}
pub(super) fn view(s: &mut Desktop) -> Markup {
    let f = &s.files;
    let highlight = s.layer(App::Files).and_then(|l| l.panel.highlight);
    let list = f.view == FileView::List;
    let ids = s.visible_ids().to_vec();
    let count = f.visible().len();
    let pages = count.div_ceil(s.page_size());
    html! {section.browser{
        div class=(format!("collection {} zoom{}",if list{"rows"}else{"tiles"},f.zoom)){
            @for i in ids{
                @let e=&f.entries()[i];
                @let img=if e.kind==Kind::Image{s.previews.get(&f.source,&e.path)}else{None};
                @let dim=matches!(highlight, Some(folio_html::Feed::Files(feed)) if !e.matches_feed(feed));
                button.item.faded[dim].picked[f.selection==Some(i)] data-action=(cmd(f.id(i))) title=(e.name){
                    div.art{(art(e,img))}
                    span{(e.name)}
                    @if list{small{(e.date())}small{(e.size())}}
                }
            }
            @if count==0{p{@if s.reads.busy(){"Loading…"}@else{"No items"}}}
        }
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
    }}
}
