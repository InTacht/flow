//! `Terminal`: reports its size in cells once it is laid out, whatever that
//! size is, the one its emulator starts at (80 × 24) included.

use flow_base::{Terminal, TerminalApi, TerminalEvent, terminal};
use flow_engine::EngineConfig;
use flow_kernel::{Size, element::measure_text, prelude::*};
use flow_testing::Headless;

#[derive(Clone, PartialEq, Props)]
struct HarnessProps {
    /// How many of the terminal's columns its box is wide.
    cols: u16,
}

/// A terminal in a box `cols` of its cells wide and 24 rows high (half a
/// cell over each way, so rounding never loses one), and the sizes it
/// reported.
#[component]
fn Harness(props: HarnessProps) -> impl IntoElement {
    let sizes = signal(Vec::<String>::new());
    let cell = measure_text("13px monospace", "0000000000") / 10.0;
    view()
        .child(
            view()
                .w(Length::from(cell * (props.cols as f32 + 0.5)))
                .h(px(18.0 * 24.5))
                .child(terminal().font_family("monospace").flex_1().on_resize(
                    move |e: &TerminalEvent| {
                        if let TerminalEvent::Resize(cols, rows) = e {
                            sizes.update(|s| s.push(format!("{cols}x{rows}")));
                        }
                    },
                )),
        )
        .child(text(move || format!("Sizes {}", sizes.get().join(", "))))
}

fn start(cols: u16) -> Headless {
    let config = EngineConfig {
        viewport: Size::new(px(1200.0), px(800.0)),
        ..EngineConfig::new(flow_testing::windowed_root_with::<Harness>(move || {
            HarnessProps { cols }
        }))
    };
    Headless::start(config).expect("the engine starts")
}

#[test]
fn the_first_layout_reports_the_size_even_at_the_one_the_emulator_starts_at() {
    let mut app = start(80);
    app.wait_for("text:Sizes 80x24").unwrap();
    let mut wider = start(81);
    wider.wait_for("text:Sizes 81x24").unwrap();
}

/// A terminal whose box widens a column every 10ms from 80 to 90, as a
/// split's handle dragged across it does, and the sizes it reported.
#[component]
fn Dragged(_props: HarnessProps) -> impl IntoElement {
    let sizes = signal(Vec::<String>::new());
    let cols = signal(80u16);
    let cell = measure_text("13px monospace", "0000000000") / 10.0;
    let _drag = set_interval(std::time::Duration::from_millis(10), move || {
        if cols.get_untracked() < 90 {
            cols.update(|c| *c += 1);
        }
    });
    view()
        .child(
            view()
                .w(move || Length::from(cell * (cols.get() as f32 + 0.5)))
                .h(px(18.0 * 24.5))
                .child(terminal().font_family("monospace").flex_1().on_resize(
                    move |e: &TerminalEvent| {
                        if let TerminalEvent::Resize(cols, rows) = e {
                            sizes.update(|s| s.push(format!("{cols}x{rows}")));
                        }
                    },
                )),
        )
        .child(text(move || format!("Sizes {}", sizes.get().join(", "))))
}

#[test]
fn a_drag_resizes_the_terminal_once_it_settles_not_at_every_column() {
    let config = EngineConfig {
        viewport: Size::new(px(1200.0), px(800.0)),
        ..EngineConfig::new(flow_testing::windowed_root_with::<Dragged>(|| {
            HarnessProps { cols: 80 }
        }))
    };
    let mut app = Headless::start(config).expect("the engine starts");
    app.wait_for("text:Sizes 80x24, 90x24").unwrap();
}

/// A terminal whose ref takes raw byte slices split mid-character and
/// mid-escape-sequence, displaying the emulator text and last title.
#[component]
fn ByteFeed(_props: HarnessProps) -> impl IntoElement {
    let term_ref = component_ref::<Terminal>();
    let title = signal(String::new());
    let output = signal(String::new());
    view()
        .child(
            view().w(px(400.0)).h(px(18.0 * 5.0)).child(
                terminal()
                    .font_family("monospace")
                    .component_ref(&term_ref)
                    .flex_1()
                    .on_title_change(move |t: &SharedString| title.set(t.to_string())),
            ),
        )
        .child(
            view()
                .test_id("write")
                .w(px(40.0))
                .h(px(20.0))
                .on_press(move || {
                    let Some(api) = term_ref.api::<TerminalApi>() else {
                        return;
                    };
                    let utf8 = "你好".as_bytes();
                    api.write_bytes(b"");
                    api.write_bytes(&utf8[..2]);
                    api.write_bytes(&utf8[2..4]);
                    api.write_bytes(&utf8[4..]);
                    api.write_bytes(b"\x1b]0;Bu");
                    api.write_bytes(b"ild\x07");
                    output.set(api.text().trim_end().to_owned());
                }),
        )
        .child(text(move || {
            format!("Out {} Title {}", output.get(), title.get())
        }))
}

#[test]
fn write_bytes_feeds_split_utf8_and_escape_chunks_without_corruption() {
    let config = EngineConfig {
        viewport: Size::new(px(600.0), px(400.0)),
        ..EngineConfig::new(flow_testing::windowed_root_with::<ByteFeed>(|| {
            HarnessProps { cols: 80 }
        }))
    };
    let mut app = Headless::start(config).expect("the engine starts");
    app.wait_for("id:write").unwrap();
    app.press("id:write").unwrap();
    app.wait_for("text:Out 你好 Title Build").unwrap();
}

fn sixteen(red: &str) -> Vec<SharedString> {
    (0..16)
        .map(|i| SharedString::from(if i == 1 { red } else { "#000000" }.to_owned()))
        .collect()
}

fn ansi_red(colors: Option<Vec<SharedString>>) -> Headless {
    let config = EngineConfig {
        viewport: Size::new(px(600.0), px(400.0)),
        ..EngineConfig::new(flow_testing::windowed_root_with::<AnsiProbe>(move || {
            AnsiProps {
                colors: colors.clone(),
            }
        }))
    };
    Headless::start(config).expect("the engine starts")
}

#[derive(Clone, PartialEq, Props)]
struct AnsiProps {
    colors: Option<Vec<SharedString>>,
}

#[component]
fn AnsiProbe(props: AnsiProps) -> impl IntoElement {
    let term_ref = component_ref::<Terminal>();
    let colors = props.colors.clone();
    let term = terminal()
        .font_family("monospace")
        .component_ref(&term_ref)
        .flex_1();
    let term = match colors {
        Some(colors) => term.ansi_colors(colors),
        None => term,
    };
    view()
        .child(
            view().w(px(400.0)).h(px(18.0 * 4.0)).child(term),
        )
        .child(
            view()
                .test_id("write")
                .w(px(40.0))
                .h(px(20.0))
                .on_press(move || {
                    if let Some(api) = term_ref.api::<TerminalApi>() {
                        api.write("\u{1b}[31mR".to_owned());
                    }
                }),
        )
        .child(
            view().test_id("dark").w(px(40.0)).h(px(20.0)).on_press(|| {
                flow_kernel::element::set_color_scheme(flow_kernel::platform::Appearance::Dark);
            }),
        )
        .child(
            view().test_id("token").w(px(40.0)).h(px(20.0)).on_press(|| {
                let theme = flow_base::Theme::from_json(
                    r##"{"cssVars":{"light":{"terminal-ansi-red":"#112233"},"dark":{"terminal-ansi-red":"#445566"}}}"##,
                )
                .expect("theme");
                flow_kernel::element::set_tokens(theme);
            }),
        )
}

fn red_color(app: &Headless) -> u32 {
    app.screen().span_style("text:R").unwrap().color.0 >> 8
}

#[test]
fn ansi_red_follows_the_color_scheme_and_theme_tokens() {
    let mut app = ansi_red(None);
    app.wait_for("id:write").unwrap();
    app.press("id:write").unwrap();
    app.wait_for("text:R").unwrap();
    assert_eq!(red_color(&app), 0xa31515);
    app.press("id:dark").unwrap();
    assert_eq!(red_color(&app), 0xcd3131);

    let mut themed = ansi_red(None);
    themed.wait_for("id:write").unwrap();
    themed.press("id:write").unwrap();
    themed.wait_for("text:R").unwrap();
    themed.press("id:token").unwrap();
    assert_eq!(red_color(&themed), 0x112233);
}

#[test]
fn ansi_colors_override_the_theme() {
    let mut app = ansi_red(Some(sixteen("#112233")));
    app.wait_for("id:write").unwrap();
    app.press("id:write").unwrap();
    app.wait_for("text:R").unwrap();
    assert_eq!(red_color(&app), 0x112233);
    app.press("id:token").unwrap();
    app.press("id:dark").unwrap();
    assert_eq!(red_color(&app), 0x112233);
}
