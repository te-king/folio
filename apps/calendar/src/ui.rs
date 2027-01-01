use crate::application::{CalendarAction as C, FOCUS_PRESET};
use crate::{Calendar, END, FIRST, Group, View, hour};
use folio_ui::{icon, nav, tool};
use maud::{Markup, html};
pub fn toolbar(c: &Calendar) -> Markup {
    html! {
                (tool(C::Previous,"Previous","prev",false))
                strong.period{(c.date.strftime("%B %Y").to_string())}
                (tool(C::Next,"Next","next",false))
                button.today data-action=(C::Today){"Today"}
                div.spacer{}
                button.add data-action=(C::New(None)) aria-label="New event"{"+" span{" Event"}}
    }
}
pub fn rail(c: &Calendar, focus: bool) -> Markup {
    html! {
                (nav(C::SetView(View::Day),"Day","calendar",c.view==View::Day))
                (nav(C::SetView(View::Week),"Week","week",c.view==View::Week))
                (nav(C::SetView(View::Month),"Month","month",c.view==View::Month))
                h3{"Calendars"}
                @for (i,g) in Group::ALL.iter().enumerate(){
                    button.group aria-label=(g.name()) aria-pressed=(c.visible[i].to_string()) data-action=(C::Group(i)){
                        i class=(format!("check group-{i}")){@if c.visible[i]{(icon("check"))}}
                        span{(g.name())}
                    }
                }

    div.spacer{}
    (nav(FOCUS_PRESET.command,FOCUS_PRESET.label,"spark",focus))
    }
}
pub fn view(c: &Calendar, highlight: bool) -> Markup {
    let days = c.days();
    if c.view == View::Month {
        return html! {section.month{
            @for label in ["Mon","Tue","Wed","Thu","Fri","Sat","Sun"]{strong{(label)}}
            @for (i,&date) in days.iter().enumerate(){
                button.other[date.month()!=c.date.month()].now[date==c.today] data-action=(C::Date(i)){
                    (date.day())
                    @for e in c.visible_events().filter(|e|e.slot.date==date && c.matches(e)){
                        span class=(format!("event-{}",e.group as usize)){(e.title)}
                    }
                }
            }
        }};
    }
    let gaps = if highlight { c.gaps() } else { vec![] };
    html! {section.week{
        div.hours{div.dayname{} @for h in FIRST..END{div{(hour(h))}}}
        @for (i,&date) in days.iter().enumerate(){
            div.day{
                button.dayname.now[date==c.today] data-action=(C::Date(i)){(date.strftime("%a %-d").to_string())}
                @for h in FIRST..END{
                    @let event=c.visible_events().find(|e|e.slot.date==date && h>=e.slot.hour && h<e.slot.hour+e.slot.duration);
                    @let gap=gaps.iter().find(|g|g.date==date && h>=g.hour && h<g.hour+g.duration);
                    div.slot{
                        @if let Some(e)=event{
                            button class=(format!("event event-{} {}",e.group as usize, if c.matches(e){""}else{"faded"})) data-action=(C::Event(e.id)) aria-label=(e.title){
                                @if h==e.slot.hour{strong{(e.title)} small{(e.slot.label())}}
                                @else{small{"Continued"}}
                            }
                        }@else if let Some(slot)=gap{
                            button.gap data-action=(C::Gap(slot.key())) aria-label=(format!("Focus {date} {}",slot.label())){}
                        }@else{
                            button.empty data-action=(C::New(Some((i,h)))) aria-label=(format!("New event {date} {}",hour(h))){}
                        }
                    }
                }
            }
        }
    }}
}
