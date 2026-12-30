use super::*;
use folio_calendar::{END, FIRST, hour};
use folio_html::Feed;

pub(super) fn view(s: &Desktop) -> Markup {
    let c = &s.calendar;
    let days = c.days();
    if c.view == View::Month {
        return html! {section.month{
            @for label in ["Mon","Tue","Wed","Thu","Fri","Sat","Sun"]{strong{(label)}}
            @for (i,&date) in days.iter().enumerate(){
                button.other[date.month()!=c.date.month()].now[date==c.today] data-action=(format!("date:{i}")){
                    (date.day())
                    @for e in c.visible_events().filter(|e|e.slot.date==date && c.matches(e)){
                        span class=(format!("event-{}",e.group as usize)){(e.title)}
                    }
                }
            }
        }};
    }
    let gaps = if s
        .layer(App::Calendar)
        .is_some_and(|l| l.panel.highlight == Some(Feed::Gaps))
    {
        c.gaps()
    } else {
        vec![]
    };
    html! {section.week{
        div.hours{div.dayname{} @for h in FIRST..END{div{(hour(h))}}}
        @for (i,&date) in days.iter().enumerate(){
            div.day{
                button.dayname.now[date==c.today] data-action=(format!("date:{i}")){(date.strftime("%a %-d").to_string())}
                @for h in FIRST..END{
                    @let event=c.visible_events().find(|e|e.slot.date==date && h>=e.slot.hour && h<e.slot.hour+e.slot.duration);
                    @let gap=gaps.iter().find(|g|g.date==date && h>=g.hour && h<g.hour+g.duration);
                    div.slot{
                        @if let Some(e)=event{
                            button class=(format!("event event-{} {}",e.group as usize, if c.matches(e){""}else{"faded"})) data-action=(format!("event:{}",e.id.0)) aria-label=(e.title){
                                @if h==e.slot.hour{strong{(e.title)} small{(e.slot.label())}}
                                @else{small{"Continued"}}
                            }
                        }@else if let Some(slot)=gap{
                            button.gap data-action=(format!("gap:{}",slot.key())) aria-label=(format!("Focus {date} {}",slot.label())){}
                        }@else{
                            button.empty data-action=(format!("new:{i}:{h}")) aria-label=(format!("New event {date} {}",hour(h))){}
                        }
                    }
                }
            }
        }
    }}
}
