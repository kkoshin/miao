//! Custom title bar: connection state and the global refresh action.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, IconName, Sizable as _, TitleBar, h_flex};
use gpui_kit::*;

use crate::app::MeowApp;
use crate::ui::common::status_dot;

impl MeowApp {
    pub(crate) fn render_title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let status_color = self.status_color(cx);

        TitleBar::new()
            .h(px(34.))
            .bg(theme.title_bar)
            .border_b_1()
            .border_color(theme.title_bar_border)
            .child(
                h_flex()
                    .h_full()
                    .w_full()
                    .px_3()
                    .gap_3()
                    .items_center()
                    .text_color(theme.foreground)
                    .child(div().flex_1())
                    .child(
                        h_flex()
                            .h_6()
                            .px_2()
                            .gap_2()
                            .items_center()
                            .rounded_full()
                            .border_1()
                            .border_color(status_color.opacity(0.25))
                            .bg(status_color.opacity(0.1))
                            .child(status_dot(status_color, 6.0))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(status_color)
                                    .child(self.connection_label()),
                            ),
                    )
                    .child(self.refresh_button(cx))
                    .child(
                        Button::new("service")
                            .ghost()
                            .small()
                            .icon(IconName::Settings)
                            .tooltip("内核服务")
                            .accessibility_label("内核服务")
                            .on_click(cx.listener(|this, _, _window, cx| {
                                this.toggle_setup(cx);
                            })),
                    ),
            )
    }
}
