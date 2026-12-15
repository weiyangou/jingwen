use super::{ACCENT, ACCENT_SOFT, INK, INK_SOFT, LINE, PAPER};
use gpui::{Div, WindowControlArea as Area, div, prelude::*, px, rgb};

// Windows handles these non-client hitboxes, including Snap and double-click zoom.
pub(super) fn controls(maximized: bool) -> Div {
    let mut row = div().flex().flex_none().h_full();
    for (id, area, glyph) in [
        ("win-min", Area::Min, "\u{e921}"),
        (
            "win-max",
            Area::Max,
            if maximized { "\u{e923}" } else { "\u{e922}" },
        ),
        ("win-close", Area::Close, "\u{e8bb}"),
    ] {
        let close = area == Area::Close;
        row = row.child(
            div()
                .id(id)
                .window_control_area(area)
                .w(px(46.))
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(10.))
                .font_family("Segoe MDL2 Assets")
                .text_color(rgb(INK_SOFT))
                .hover(move |s| {
                    if close {
                        s.bg(rgb(0xC42B1C)).text_color(rgb(PAPER))
                    } else {
                        s.bg(rgb(LINE)).text_color(rgb(INK))
                    }
                })
                .child(glyph),
        );
    }
    row
}

pub(super) fn illustration() -> Div {
    let line = |width: f32, color: u32| div().w(px(width)).h(px(5.)).rounded(px(2.)).bg(rgb(color));
    let page = || {
        div()
            .absolute()
            .w(px(78.))
            .h(px(94.))
            .rounded(px(10.))
            .border_1()
            .border_color(rgb(LINE))
    };
    div()
        .relative()
        .w(px(112.))
        .h(px(114.))
        .mb(px(14.))
        .child(page().left(px(26.)).top(px(1.)).bg(rgb(0xEAECE8)))
        .child(
            page()
                .left(px(9.))
                .top(px(12.))
                .bg(rgb(PAPER))
                .flex()
                .flex_col()
                .pt(px(17.))
                .pl(px(12.))
                .gap(px(8.))
                .child(line(28., INK))
                .child(line(51., 0xDEDCD6))
                .child(line(39., ACCENT))
                .child(line(50., 0xDEDCD6))
                .child(line(25., 0xDEDCD6)),
        )
        .child(
            div()
                .absolute()
                .right(px(2.))
                .bottom(px(0.))
                .size(px(40.))
                .rounded_full()
                .bg(rgb(ACCENT_SOFT))
                .border_2()
                .border_color(rgb(PAPER))
                .flex()
                .items_center()
                .justify_center()
                .font_family("Segoe MDL2 Assets")
                .text_color(rgb(ACCENT))
                .text_size(px(18.))
                .child("\u{e72e}"),
        )
}
