mod interaction;
mod preview;
use super::*;
use crate::state::{
    PanelChange,
    interaction::{ChangeMode, RefreshNotice},
};
use folio_files::storage::Kind;
use folio_html::{Block, Feed};
use std::sync::Arc;
fn rows(s: &Desktop, app: App, feed: Feed, limit: usize) -> (usize, Vec<(String, String, String)>) {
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
            let data = s
                .browser(app)
                .files
                .feed(crate::state::file_feed(feed), limit);
            (
                data.count,
                data.ids
                    .iter()
                    .map(|&i| {
                        let entry = &s.browser(app).files.entries()[i];
                        (
                            files::cmd(s.browser(app).files.id(i)),
                            entry.name.clone(),
                            entry.size(),
                        )
                    })
                    .collect(),
            )
        }
    }
}

#[derive(PartialEq)]
pub struct PanelView {
    pub app: App,
    pub presentation: Presentation,
    pub anchor: crate::state::Anchor,
    pub title: String,
    pub blocks: Vec<PanelBlock>,
}

/// Resolved data for the small, validated panel grammar. Escaping happens
/// when a new block actually needs HTML.
#[derive(PartialEq)]
pub enum PanelBlock {
    Heading(String, Presentation, bool),
    Widget(interaction::Widget),
    Context(String, Vec<String>),
    Refresh(Arc<RefreshNotice>),
    Interaction {
        changed: bool,
        undo: bool,
        available: bool,
    },
    Number {
        label: String,
        name: String,
        value: i64,
    },
    Calculated(Option<i64>, String),
    Prefix {
        app: App,
        value: String,
        placeholder: String,
    },
    Names {
        plan: Result<folio_files::rename::RenamePlan, String>,
        submit: String,
        undo: bool,
        demo: bool,
    },
    Paragraph(String),
    Count(usize, String),
    List(Vec<(String, String, String)>),
    Form {
        app: App,
        draft: bool,
        value: String,
        placeholder: String,
        submit: String,
    },
}

impl Render for PanelBlock {
    fn render(&self) -> Markup {
        match self {
            Self::Widget(widget) => widget.render(),
            Self::Context(context, facts) => html! {div.provider{
                strong{(context)}
                @for fact in facts{small{(fact)}}
            }},
            Self::Refresh(notice) => html! {div.refresh-notice{
                div role="status" aria-live="polite"{
                    strong{"App updated"}
                    @if !notice.discarded.is_empty(){
                        span{"Cleared edits to "(notice.discarded.join(", "))"."}
                    }
                    @if notice.undo_lost{span{"Undo is no longer available."}}
                }
                button data-action="dismiss-update" aria-label="Dismiss update"{(dark("close"))}
            }},
            Self::Interaction {
                changed,
                undo,
                available,
            } => html! {div.actions.provider-actions{
                @if *available {
                    @if *changed{button.primary data-action="preview-change"{"Review changes"}}
                    @if *undo{button data-action="restore-change"{"Review undo"}}
                    button data-action="inspect"{"Refresh"}
                }@else{small{"Provider disconnected"}}
            }},
            Self::Heading(title, mode, native) => html! {
                div.heading{
                    strong title=(title){(title)}
                    @if *mode==Presentation::Inline{
                        button data-action="popup" title="Float over window" aria-label="Float over window"{(dark("maximize"))}
                    }@else{
                        @if !native{button data-action="inline" title="Return inline" aria-label="Return inline"{(dark("split"))}}
                        button data-action="corner" title="Move to next corner" aria-label="Move to next corner"{(dark("next"))}
                    }
                    button data-action="detach" title="Open in separate window" aria-label="Open in separate window"{(dark("application"))}
                    button data-action="dismiss" aria-label="Dismiss panel"{(dark("close"))}
                }
            },
            Self::Number { label, name, value } => html! {
                div.number{
                    span{(label)}
                    div.stepper{
                        button data-action=(format!("decrease:{name}")) aria-label=(format!("Decrease {label}")){"−"}
                        strong aria-live="polite"{(value)}
                        button data-action=(format!("increase:{name}")) aria-label=(format!("Increase {label}")){"+"}
                    }
                }
            },
            Self::Calculated(value, label) => {
                html! {output aria-live="polite"{(value.map_or_else(||"—".into(),|v|v.to_string()))"  "(label)}}
            }
            Self::Prefix {
                app,
                value,
                placeholder,
            } => {
                let field = format!("{}-prefix", app.key());
                html! {input value=(value) id=(field) data-field=(field) data-enter="review-names" aria-label=(placeholder) placeholder=(placeholder);}
            }
            Self::Names {
                plan,
                submit,
                undo,
                demo,
            } => html! {div.names{
                @if *undo {button.primary data-action="undo-names"{"Undo demo rename"}}
                @match plan{
                  Err(reason)=>p{(reason)},
                  Ok(plan)=>{
                    p{(plan.changes())" of "(plan.total())" photos" @if plan.total()>plan.rows().len(){" · first "(plan.rows().len())" shown"}}
                    @for row in plan.rows(){
                        button.name-row data-action=(format!("toggle-name:{}:{}",row.id.snapshot,row.id.index)) aria-pressed=(row.to.is_some().to_string()){
                           span.tick aria-hidden="true"{@if row.to.is_some(){(dark("check"))}}
                           span.names-text{
                               small{(row.from)}
                               strong{(row.to.as_deref().unwrap_or("Excluded"))}
                           }
                        }
                    }
                    @if !demo{small{"Read-only preview"}}
                    @if plan.changes()>0{button.primary data-action="review-names"{(submit)}}
                  }
                }
            }},
            Self::Paragraph(text) => html! {p{(text)}},
            Self::Count(count, label) => html! {output{(count)"  "(label)}},
            Self::List(items) => html! {ol{
                @if items.is_empty(){li{"No results"}}
                @for (cmd,title,info) in items{
                    li{button data-action=(cmd){strong{(title)} small{(info)}}}
                }
            }},
            Self::Form {
                app,
                draft,
                value,
                placeholder,
                submit,
            } => {
                let (field, action, key) = if *draft {
                    ("calendar-title".into(), "review", "title")
                } else {
                    (format!("{}-query", app.key()), "filter", "query")
                };
                html! {form{
                    input value=(value) id=(field) name=(key) data-field=(field) data-enter=(action) required[*draft] aria-label=(placeholder) placeholder=(placeholder);
                    button.primary type="button" data-action=(action) data-field=(field){(submit)}
                }}
            }
        }
    }
}

impl PanelView {
    pub fn class(&self) -> String {
        match self.presentation {
            Presentation::Inline => "panel".into(),
            Presentation::Popup => format!("panel popup {}", self.anchor.class()),
            Presentation::Window => "panel standalone".into(),
        }
    }
}

impl Render for PanelView {
    fn render(&self) -> Markup {
        let class = self.class();
        html! {aside class=(class) data-panel="true" id=(format!("panel-{}",self.app.key())) data-app=(self.app.key()) data-action="activate" aria-label=(self.title){
            @for block in &self.blocks { (block) }
        }}
    }
}

pub(super) fn panel(s: &Desktop, app: App, layer: &crate::state::Layer) -> PanelView {
    let p = &layer.panel;
    let mut blocks = Vec::new();
    if layer.presentation != Presentation::Window {
        blocks.push(PanelBlock::Heading(
            p.title.clone(),
            layer.presentation,
            matches!(app, App::Guest(_)),
        ));
    }
    if let Some(binding) = &layer.binding {
        let snapshot = &binding.snapshot;
        let status = if binding.stale {
            " · Updating…"
        } else if snapshot.live {
            " · Live"
        } else {
            ""
        };
        blocks.push(PanelBlock::Context(
            format!("{}{status}", snapshot.context),
            snapshot.facts.clone(),
        ));
        if let Some(notice) = &binding.notice {
            blocks.push(PanelBlock::Refresh(notice.clone()));
        }
    }
    let count = |feed| rows(s, app, feed, 0).0;
    for block in &p.blocks {
        let rendered = match block {
            Block::Property(key) | Block::Collection(key) | Block::Invoke(key) => {
                let Some(widget) = layer
                    .binding
                    .as_ref()
                    .and_then(|b| interaction::Widget::resolve(b, key))
                else {
                    continue;
                };
                PanelBlock::Widget(widget)
            }
            Block::Number(n) | Block::BoundNumber(n) => PanelBlock::Number {
                label: n.label.clone(),
                name: n.name.clone(),
                value: layer.values.get(&n.name).unwrap(),
            },
            Block::Calculation(expr, label) => {
                PanelBlock::Calculated(expr.evaluate(&layer.values, &count), label.clone())
            }
            Block::Conditional(expr, text) => {
                if expr.evaluate(&layer.values, &count).is_none_or(|v| v == 0) {
                    continue;
                }
                PanelBlock::Paragraph(text.clone())
            }
            Block::BoundList(feed, name) => {
                PanelBlock::List(rows(s, app, *feed, layer.values.get(name).unwrap() as usize).1)
            }
            Block::Rename {
                placeholder,
                submit,
                ..
            } => {
                blocks.push(PanelBlock::Prefix {
                    app,
                    value: s.form_value(app, layer, block).to_owned(),
                    placeholder: placeholder.clone(),
                });
                let files = &s.browser(app).files;
                PanelBlock::Names {
                    plan: layer.plan_names(files).map_err(|e| e.to_string()),
                    submit: submit.clone(),
                    undo: files.can_undo_names(),
                    demo: files.demo(),
                }
            }
            Block::Paragraph(text) => PanelBlock::Paragraph(text.clone()),
            Block::Count(feed, label) => PanelBlock::Count(rows(s, app, *feed, 0).0, label.clone()),
            Block::List(feed, n) => PanelBlock::List(rows(s, app, *feed, *n).1),
            Block::Draft {
                placeholder,
                submit,
            }
            | Block::Filter {
                placeholder,
                submit,
            } => {
                let draft = matches!(block, Block::Draft { .. });
                PanelBlock::Form {
                    app,
                    draft,
                    value: s.form_value(app, layer, block).to_owned(),
                    placeholder: placeholder.clone(),
                    submit: submit.clone(),
                }
            }
        };
        blocks.push(rendered);
    }
    if let Some(binding) = &layer.binding {
        blocks.push(PanelBlock::Interaction {
            changed: binding.has_changes(layer),
            undo: binding.undo.is_some(),
            available: s.plugins.contains_key(&app),
        });
    }
    PanelView {
        app,
        presentation: layer.presentation,
        anchor: layer.anchor,
        title: p.title.clone(),
        blocks,
    }
}

impl Scene {
    /// Blitz already applied this edit. Do not reparse the user's own input
    /// when the next model, frame or preview update arrives.
    pub fn record_edit(&mut self, app: App, text: &str) {
        for window in &mut self.windows {
            if let Some(panel) = &mut window.panel
                && panel.app == app
            {
                for block in &mut panel.blocks {
                    if let PanelBlock::Form { value, .. } | PanelBlock::Prefix { value, .. } = block
                    {
                        text.clone_into(value);
                        return;
                    }
                }
            }
        }
    }
}

fn editor(value: &str, placeholder: &str, cmd: &str, text: &str) -> Markup {
    html! {input id="editor" data-enter=(cmd) value=(value) aria-label=(placeholder) placeholder=(placeholder);
    button.primary data-action=(cmd){(text)}}
}
fn window_menu(s: &Desktop, menu: &crate::state::WindowMenu) -> Markup {
    let shell = &s.windows.shell;
    html! {
        @if menu.pages() == 0 { p{"No open windows"} }
        @for (index, id) in menu.rows() {
            div.window-row {
                @if let Some(window) = s.windows.get(id) {
                    @let (label, glyph) = window_label(s,window);
                    @let minimized = shell.minimized(id);
                    @let current = shell.active() == Some(id);
                    button.window-name.current[current] data-action=(format!("window:show:{index}"))
                        aria-label=(if minimized {format!("Restore {label}")} else {format!("Show {label}")})
                        aria-current=(current.to_string()){
                        (dark(glyph))
                        span{(label.as_ref()) @if minimized {small{"Minimized"}}}
                    }
                    @if !minimized {
                        button aria-label=(format!("Minimize {label}")) data-action=(format!("window:hide:{index}")){(dark("minimize"))}
                    }
                    button aria-label=(format!("Close {label}")) data-action=(format!("window:close:{index}")){(dark("close"))}
                } @else {
                    small{"Window closed"}
                }
            }
        }
        div.window-actions{
            button.tile data-action="split"{(dark("split")) "Tile windows"}
            @if menu.pages()>1 {
                @if menu.page()>0 {button data-action="window:prev" aria-label="Previous windows"{(dark("prev"))}}
                span aria-live="polite"{(menu.page()+1)" / "(menu.pages())}
                @if menu.page()+1<menu.pages() {button data-action="window:next" aria-label="Next windows"{(dark("next"))}}
            }
        }
    }
}

pub(super) fn dialog(s: &Desktop) -> Markup {
    let Some(dialog) = &s.dialog else {
        return html! {};
    };
    let cal = s.context == App::Calendar;
    html! {div.scrim{
        section.modal.quit-review[matches!(dialog,Dialog::Quit(_))].window-menu[matches!(dialog,Dialog::Windows(_))] role="dialog" aria-modal="true" aria-labelledby="dialog-title"{
            div.heading{
                strong id="dialog-title"{
                    @match dialog{
                        Dialog::Windows(_)=>{"Windows"}
                        Dialog::Quit(_)=>{"Quit Folio?"}
                        Dialog::PanelReview(review)=>@match review.change {
                            PanelChange::CloseWindow(_)=>{"Close " (window_label(s, s.context.owner()).0.as_ref()) "?"}
                            PanelChange::Dismiss(_)=>{"Close this panel?"}
                            _=>{"Replace this panel?"}
                        }
                        Dialog::Waiting(..)=>{"App controls"}
                        Dialog::Proposal(p)=>{(match p.change.mode{ChangeMode::Undo=>"Review undo",ChangeMode::Action(_)=>"Review action",ChangeMode::Edit=>"Review changes"})}
                        Dialog::Property{label,..}=>{(label)}
                        Dialog::Closed=>{"Window closed"}
                        Dialog::Ask=>{"Ask Folio"}
                        Dialog::Search=>{"Search " (if cal{"Calendar"}else{"Files"})}
                        Dialog::Draft(..)=>{"New event"}
                        Dialog::Event(_)=>{"Event details"}
                        Dialog::File(_)=>{"Quick look"}
                        Dialog::Names(_)=>{"Review photo names"}
                        Dialog::Review(review) if review.refining()=>{"Refine suggestion"}
                        Dialog::Review(_)=>{"Review suggestion"}
                    }
                }
                @if !matches!(dialog,Dialog::Waiting(_,crate::state::interaction::Job::Apply(_))){
                    button data-action="cancel" aria-label="Cancel"{(dark("close"))}
                }
            }
            @match dialog{
                Dialog::Windows(menu)=>(window_menu(s, menu)),
                Dialog::Quit(review)=>{
                    p{
                        @if review.ends_clients() {
                            "Folio will ask each window to close. You can save your work or cancel quitting. Closed windows stay closed."
                        } @else {
                            "These changes will be lost when you quit."
                        }
                    }
                    div.scroll-region.quit-losses{
                        @if review.calendar_changes {
                            div.draft-impact { div.loss { "Discard changes to Calendar events" } }
                        }
                        @for (app,drafts) in review.losses() {
                            div.quit-owner{
                                strong{(window_label(s,app.owner()).0.as_ref())}
                                @if matches!(app, App::Guest(_)) { small{"Native window"} }
                            }
                            (preview::drafts(drafts))
                        }
                    }
                    div.actions.replace-actions{
                        button data-action="cancel"{"Keep working"}
                        button.danger data-action="confirm-quit"{"Quit Folio"}
                    }
                }
                Dialog::PanelReview(review)=>{
                    @match &review.change {
                        PanelChange::Inspect(_)=>p{"Folio will read the app’s current controls and replace this panel. This won’t change the app."}
                        PanelChange::Dismiss(_)=>p{"Closing the panel will discard the changes below."}
                        PanelChange::CloseWindow(_)=>p{
                            @if review.requests_native_close() {
                                "If the app closes this window, Folio will discard its panel. No edits will be sent to the app."
                            }
                            @else if s.layer(s.context).is_some() {"This will close the window and its panel."}
                            @else {"This will close the window."}
                        }
                        PanelChange::Preset(change)=>@if let Some(panel)=&change.panel {
                            p{"Switch to " strong{(panel.title)} "?"}
                        }
                    }
                    @if review.releases_access() {
                        small{"Folio will give up access to the inspected controls. No changes will be sent to the app."}
                    }
                    div.scroll-region{(preview::drafts(review.change.drafts()))}
                    @let (keep, confirm) = match review.change {
                        PanelChange::CloseWindow(_) if review.requests_native_close() => ("Keep window", "Ask to close"),
                        PanelChange::CloseWindow(_) => ("Keep window", "Close window"),
                        PanelChange::Dismiss(_) => ("Keep panel", "Close panel"),
                        _ => ("Keep panel", "Replace panel"),
                    };
                    div.actions.replace-actions{
                        button data-action="cancel"{(keep)}
                        button.danger data-action="confirm-panel"{(confirm)}
                    }
                }
                Dialog::Waiting(_,job)=>p{(match job{
                    crate::state::interaction::Job::Inspect=>"Reading this window…",
                    crate::state::interaction::Job::Prepare(_)=>"Checking the selection…",
                    crate::state::interaction::Job::Apply(_)=>"Applying reviewed changes…",
                })},
                Dialog::Proposal(proposal)=>@if let Some(binding)=s.binding(s.context){
                    @if let App::Guest(id) = s.context {
                        small{"Application · "(s.windows.names[&id])}
                    }
                    (interaction::review(&binding.snapshot,proposal))
                }
                Dialog::Property{value,max_length,..}=>{
                    p{"Up to "(max_length)" characters. This changes the draft."}
                    (editor(value,"Enter text","save-property","Update draft"))
                }
                Dialog::Closed=>{p{"This request ended when its window closed."}}
                Dialog::Ask=>{
                    @if let App::Guest(id)=s.context{
                        p{"For "(s.windows.names[&id]) (if s.plugins.contains_key(&s.context){" · integration enabled"}else{" · local controls only"})}
                    }@else if s.context==App::Local{p{"Standalone · local controls only"}}@else{p{"For " (if cal{"Calendar"}else{"Files"})}}
                    div.actions{
                        @if s.plugins.contains_key(&s.context){button data-action="inspect"{"App controls"}}
                        @if cal{button data-action="focus"{"Focus time"} button data-action="agenda"{"Agenda"}}
                        @else if s.context.capabilities()==folio_html::Capabilities::Files{button data-action="images"{"Images"} button data-action="largest"{"Largest files"} button data-action="refine"{"Quick search"} button data-action="rename"{"Number photos"}}
                        button data-action="tickets"{"Ticket forecast"}
                        @if s.context.capabilities()==folio_html::Capabilities::Local{button data-action="print-estimate"{"Print estimate"}}
                    }
                    @if s.generating(){p{"Waiting for local model…"}}
                    @else if s.model_enabled(){(editor("","Describe a panel…","generate","Generate"))}
                }
                Dialog::Search=>{(editor(if cal{&s.calendar.query}else{s.browser(s.context).files.query()},"Contains…","filter","Search"))}
                Dialog::Draft(slot,title)=>{
                    p{(slot.date.strftime("%A, %B %-d").to_string())" · "(slot.label())}
                    (editor(title,"Event title","save","Save event"))
                }
                Dialog::Event(id)=>@if let Some(e)=s.calendar.event(*id){
                    h2{(e.title)}
                    p{(e.slot.date.strftime("%A, %B %-d").to_string())" · "(e.slot.label())}
                    button.danger data-action="remove"{"Remove event"}
                }
                Dialog::File(id)=>@if let Some(e)=s.browser(s.context).files.entry(*id){
                    @let browser=s.browser(s.context);
                    h2{(e.name)}
                    p{(e.kind.label())" · "(e.size())" · "(e.date())}
                    @if e.kind==Kind::Image && let Some(src)=browser.previews.get(&e.path){img src=(src.as_ref()) alt=(e.name);}
                    @if let Some(body)=&browser.text{pre{(body)}}@else if e.kind==Kind::Text{p{(if browser.reads.busy(){"Loading…"}else{"Preview unavailable"})}}
                }
                Dialog::Names(plan)=>{
                    @for row in plan.rows(){
                        @if let Some(to)=&row.to{p{(row.from)" → "strong{(to)}}}
                    }
                    @if s.browser(s.context).files.demo(){
                        button.primary data-action="apply-names"{"Apply to demo"}
                    }@else{
                        p{"Read-only folder. No files will be changed."}
                    }
                }
                Dialog::Review(review)=>{
                    @let change=&review.replacement;
                    @if !review.refining() {
                        p{(if change.panel.is_some(){"Replace the current panel?"}else{"Dismiss the current panel?"})}
                    }
                    @if review.has_inspection() {
                        @if change.keeps_access() {
                            small{"Folio will keep access to the inspected controls. App changes still need approval."}
                        } @else {
                            small{"Folio will give up access to the inspected controls. Choose App controls to inspect again."}
                        }
                    }
                    @let layout=review.preview();
                    @if change.panel.is_some() && !review.refining() {
                        div.review-mode {
                            strong{(if layout.is_some() {"Layout preview"} else {"HTML source"})}
                            button id="review-toggle" data-action=(if layout.is_some() {"view-source"} else {"view-layout"}) {
                                (if layout.is_some() {"View HTML"} else {"View layout"})
                            }
                        }
                    }
                    div.scroll-region {
                        (preview::drafts(&change.drafts))
                        @if let Some(panel) = layout {
                            (preview::layout(panel))
                        } @else {
                            pre.review-source{(change.source)}
                        }
                    }
                    @if review.refining() {
                        @if s.generating() {
                            p{"Updating preview…"}
                        } @else {
                            input id="editor" data-enter="generate" aria-label="Changes to this suggestion" placeholder="What would you change?";
                        }
                    }
                    div.actions.review-actions {
                        @if review.refining() {
                            button data-action="view-layout"{(if s.generating() {"Stop and go back"} else {"Back"})}
                            @if !s.generating() {
                                button.primary data-action="generate"{"Update preview"}
                            }
                        } @else {
                            @if change.panel.is_some() && s.model_enabled() {
                                button data-action="refine-preview"{"Refine"}
                            }
                            button.primary data-action="accept"{"Apply"}
                        }
                    }
                }
            }
        }
    }}
}
