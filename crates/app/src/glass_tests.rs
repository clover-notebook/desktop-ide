//! Draws glass with the renderer of this system and looks at the pixels.

use core::prelude::v1::test;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::look::glass;

/// The window has twice as many pixels where the screen of the test has a scale of 2.
const WINDOW: (f32, f32) = (400., 300.);
/// Glass from 100, 50 to 300, 250.
const GLASS: (f32, f32, f32) = (100., 50., 200.);
const LINE: f32 = 150.;

#[derive(Clone, Copy)]
struct Scene {
    tint: u8,
    shadow: bool,
    /// A solid line on top of the glass, which it must not show.
    line: bool,
}

impl Render for Scene {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let stripe = |index: usize| {
            let color = if index.is_multiple_of(2) {
                black()
            } else {
                white()
            };
            div().w(px(4.)).h_full().flex_none().bg(color)
        };
        let shadow = BoxShadow {
            color: black(),
            offset: point(px(0.), px(8.)),
            blur_radius: px(24.),
            spread_radius: px(0.),
            inset: false,
        };
        let (left, top, size) = GLASS;
        let window = div().size_full().relative().flex().bg(white());
        window.children((0..100).map(stripe)).child(
            div()
                .absolute()
                .left(px(left))
                .top(px(top))
                .size(px(size))
                .rounded(px(12.))
                .border_1()
                .border_color(rgb(0x808080))
                .bg(glass(rgb(0x00ff00).into(), self.tint))
                .when(self.shadow, |element| element.shadow(vec![shadow]))
                .when(self.line, |element| {
                    let line = div().absolute().top(px(LINE - top)).left_0().right_0();
                    element.child(line.h(px(2.)).bg(rgb(0xff0000)))
                }),
        )
    }
}

/// The colors of the scene at any place of the window.
type Pixels = Box<dyn Fn(f32, f32) -> [i32; 3]>;

fn draw(scenes: Vec<Scene>) -> Vec<Pixels> {
    let window_size = size(px(WINDOW.0), px(WINDOW.1));
    let drawn = Rc::new(RefCell::new(Vec::new()));
    if cfg!(windows) {
        // Its renderer needs a window.
        let drawn = drawn.clone();
        platform::application().run(move |cx| {
            cx.set_quit_mode(QuitMode::Explicit);
            let bounds = Bounds::new(point(px(0.), px(0.)), window_size);
            cx.spawn(async move |cx| {
                for scene in scenes {
                    let options = WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(bounds)),
                        titlebar: None,
                        ..WindowOptions::default()
                    };
                    let opened =
                        cx.update(|cx| cx.open_window(options, move |_, cx| cx.new(|_| scene)));
                    let picture = opened.await.unwrap().update(cx, |_, window, cx| {
                        // The view can't be drawn while it is updated.
                        let drawn = drawn.clone();
                        window.defer(cx, move |window, cx| {
                            window.draw(cx).clear(cx);
                            drawn.borrow_mut().push(window.render_to_image().unwrap());
                            window.remove_window();
                        });
                    });
                    picture.unwrap();
                }
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    } else {
        let text = Arc::new(NoopTextSystem);
        let mut cx = HeadlessAppContext::with_platform(text, Arc::new(()), || {
            platform::current_headless_renderer()
        });
        for scene in scenes {
            let window = cx
                .open_window(window_size, |_, cx| cx.new(|_| scene))
                .unwrap();
            cx.run_until_parked();
            drawn
                .borrow_mut()
                .push(cx.capture_screenshot(window.into()).unwrap());
        }
    }
    let pictures = drawn.take().into_iter().map(|image| {
        let scale = image.width() as f32 / WINDOW.0;
        let at = move |x: f32, y: f32| {
            let [red, green, blue, _] = image.get_pixel((x * scale) as u32, (y * scale) as u32).0;
            [red, green, blue].map(i32::from)
        };
        Box::new(at) as Pixels
    });
    pictures.collect()
}

fn apart(left: [i32; 3], right: [i32; 3]) -> i32 {
    (0..3).map(|at| (left[at] - right[at]).abs()).max().unwrap()
}

#[test]
fn glass_softens_what_is_behind_it_and_nothing_else() {
    let plain = Scene {
        tint: 0,
        shadow: false,
        line: false,
    };
    let pictures = draw(vec![
        plain,
        Scene { tint: 50, ..plain },
        Scene { tint: 100, ..plain },
        Scene {
            shadow: true,
            ..plain
        },
        Scene {
            line: true,
            ..plain
        },
    ]);
    let [clear, half, full, raised, lined] = pictures.as_slice() else {
        panic!("{} pictures", pictures.len());
    };
    // Beside it, the stripes are as sharp as ever.
    assert_eq!((clear(50., 20.), clear(54., 20.)), ([0; 3], [255; 3]));
    // In its middle they melt together to a gray.
    for x in (180..220).step_by(2) {
        let color = clear(x as f32, LINE);
        assert!(apart(color, [128; 3]) < 40, "{color:?} at {x}");
    }

    // The tint is as strong as it says.
    let [red, green, blue] = half(200., LINE);
    assert!(
        (40..90).contains(&red) && (170..215).contains(&green),
        "{:?}",
        [red, green, blue]
    );
    assert!(apart(full(200., LINE), [0, 255, 0]) < 3);

    // Its shadow falls around it, but doesn't make it darker.
    assert!(raised(206., 256.)[0] < clear(206., 256.)[0] - 40);
    assert!(apart(raised(200., LINE), clear(200., LINE)) < 8);

    // What is on the glass is sharp, and the glass doesn't show it.
    assert_eq!(lined(200., LINE + 1.), [255, 0, 0]);
    for y in [LINE - 6., LINE + 8.] {
        assert!(
            apart(lined(200., y), clear(200., y)) < 3,
            "{:?}",
            lined(200., y)
        );
    }
}
