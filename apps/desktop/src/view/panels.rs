use super::*;
use folio_files::storage::Kind;
use folio_html::{Block, Feed, Panel};
fn rows(s: &Desktop, feed: Feed, limit: usize) -> (usize, Vec<(String, String, String)>) {
    let c = &s.calendar;
    match feed {
        Feed::Gaps => {
            let gaps = c.gaps();
            (
                gaps.len(),
                gaps.into_iter()
                    .take(limit)
                    .map(|g| {
                        (
                            format!("gap:{}", g.key()),
                            g.date.strftime("%a, %b %-d").to_string(),
                            g.label(),
                        )
                    })
                    .collect(),
            )
        }
        Feed::Events => {
            let dates = c.days();
            let mut entries = c
                .visible_events()
                .filter(|e| dates.contains(&e.slot.date) && c.matches(e))
                .collect::<Vec<_>>();
            entries.sort_by_key(|e| (e.slot.date, e.slot.hour));
            (
                entries.len(),
                entries
                    .into_iter()
                    .take(limit)
                    .map(|e| {
                        (
                            format!("event:{}", e.id.0),
                            e.title.clone(),
                            format!("{} · {}", e.slot.date.strftime("%a"), e.slot.label()),
                        )
                    })
                    .collect(),
            )
        }
        Feed::Files(feed) => {
            let data = s.files.feed(feed, limit);
            (
                data.count,
                data.ids
                    .iter()
                    .map(|&i| {
                        let entry = &s.files.entries()[i];
                        (files::cmd(s.files.id(i)), entry.name.clone(), entry.size())
                    })
                    .collect(),
            )
        }
    }
}
pub(super) fn panel(s: &Desktop, app: App, p: &Panel) -> Markup {
    let draft = s.layer(app).and_then(|l| l.draft.as_deref());
    let field = format!("{}-query", name(app));
    html! {aside.panel aria-label=(p.title){
        div.heading{strong{(p.title)} button data-action="dismiss" aria-label="Dismiss panel"{(dark("close"))}}
        @for block in &p.blocks{
            @match block{
                Block::Paragraph(text)=>p{(text)},
                Block::Count(feed,label)=>output{(rows(s,*feed,0).0)"  "(label)},
                Block::List(feed,n)=>{
                    @let (_,items)=rows(s,*feed,*n);
                    ol{
                        @if items.is_empty(){li{"No results"}}
                        @for (cmd,title,info) in items{
                            li{button data-action=(cmd){strong{(title)} small{(info)}}}
                        }
                    }
                }
                Block::Draft{placeholder,submit}=>{
                    form{
                        input value=(draft.unwrap_or_default()) id="calendar-title" name="title" data-field="calendar-title" data-enter="review" required aria-label=(placeholder) placeholder=(placeholder);
                        button.primary type="button" data-action="review" data-field="calendar-title"{(submit)}
                    }
                }
                Block::Filter{placeholder,submit}=>{
                    @let q=if app==App::Calendar{&s.calendar.query}else{s.files.query()};
                    form{
                        input id=(field) name="query" data-field=(field) data-enter="filter" aria-label=(placeholder) placeholder=(placeholder) value=(draft.unwrap_or(q));
                        button.primary type="button" data-action="filter" data-field=(field){(submit)}
                    }
                }
            }
        }
    }}
}
fn editor(value: &str, placeholder: &str, cmd: &str, text: &str) -> Markup {
    html! {input id="editor" data-enter=(cmd) value=(value) aria-label=(placeholder) placeholder=(placeholder);
    button.primary data-action=(cmd){(text)}}
}
pub(super) fn dialog(s: &mut Desktop) -> Markup {
    let Some(dialog) = &s.dialog else {
        return html! {};
    };
    let cal = s.context == App::Calendar;
    html! {div.scrim{
        section.modal role="dialog" aria-modal="true"{
            div.heading{
                strong{
                    @match dialog{
                        Dialog::Ask=>{"Ask Folio"}
                        Dialog::Search=>{"Search " (if cal{"Calendar"}else{"Files"})}
                        Dialog::Draft(..)=>{"New event"}
                        Dialog::Event(_)=>{"Event details"}
                        Dialog::File(_,_)=>{"Quick look"}
                        Dialog::Review(_,_)=>{"Review suggestion"}
                    }
                }
                button data-action="cancel" aria-label="Cancel"{(dark("close"))}
            }
            @match dialog{
                Dialog::Ask=>{
                    p{"For " (if cal{"Calendar"}else{"Files"})}
                    div.actions{
                        @if cal{button data-action="focus"{"Focus time"} button data-action="agenda"{"Agenda"}}
                        @else{button data-action="images"{"Images"} button data-action="largest"{"Largest files"} button data-action="refine"{"Quick search"}}
                    }
                    @if s.pending{p{"Waiting for local model…"}}
                    @else if s.model.is_some(){(editor("","Describe a panel…","generate","Generate"))}
                }
                Dialog::Search=>{(editor(if cal{&s.calendar.query}else{s.files.query()},"Contains…","filter","Search"))}
                Dialog::Draft(slot,title)=>{
                    p{(slot.date.strftime("%A, %B %-d").to_string())" · "(slot.label())}
                    (editor(title,"Event title","save","Save event"))
                }
                Dialog::Event(id)=>@if let Some(e)=s.calendar.event(*id){
                    h2{(e.title)}
                    p{(e.slot.date.strftime("%A, %B %-d").to_string())" · "(e.slot.label())}
                    button.danger data-action="remove"{"Remove event"}
                }
                Dialog::File(id,text)=>@if let Some(e)=s.files.entry(*id){
                    h2{(e.name)}
                    p{(e.kind.label())" · "(e.size())" · "(e.date())}
                    @if e.kind==Kind::Image && let Some(src)=s.previews.get(&s.files.source,&e.path){img src=(src) alt=(e.name);}
                    @if let Some(body)=text{pre{(body)}}@else if e.kind==Kind::Text{p{(if s.reads.busy(){"Loading…"}else{"Preview unavailable"})}}
                }
                Dialog::Review(source,panel)=>{
                    p{(if panel.is_some(){"Replace the current panel?"}else{"Dismiss the current panel?"})}
                    pre{(source)}
                    button.primary data-action="accept"{"Apply"}
                }
            }
        }
    }}
}
