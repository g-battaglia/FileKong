//! Native `FileKong` application entry point.

/// Opens a native window using the configured Iced renderer.
fn main() -> iced::Result {
    iced::application(|| (), |_: &mut (), _: ()| {}, view)
        .title("FileKong")
        .run()
}

/// Empty workspace before any connection has been configured.
fn view(_: &()) -> iced::Element<'_, ()> {
    iced::widget::center(iced::widget::text("FileKong").size(26)).into()
}
