//! Clover Notebook, an IDE for C and C++.

// The colors of code are one large JSON value.
#![recursion_limit = "256"]
// Without this, Windows opens a console behind the window.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod anchors;
mod art;
mod ask;
mod assembly_page;
mod assets;
mod beside;
mod blocks;
mod bookmarks;
mod brackets;
mod breakpoint_form;
mod build_tool;
mod builder;
mod bytes_page;
mod cant_start;
mod change_marks;
mod code;
mod code_colors;
mod code_form;
mod code_map;
mod color_settings;
mod commits;
mod comparison;
mod compiler_settings;
mod coverage;
mod dates;
mod debug_console;
mod debug_marks;
mod debug_panel;
mod debugger;
mod document;
mod download_settings;
mod drawing_page;
mod drawn_panel;
mod edits;
mod explanation;
mod explorer;
mod finish;
mod folders_page;
mod font_settings;
mod fonts;
mod fuzzy;
mod git;
mod git_panel;
mod github;
mod github_panel;
#[cfg(test)]
mod glass_tests;
mod hidden_letters;
mod hierarchy;
mod hints;
mod history_panel;
mod input_form;
mod libraries;
mod library_about;
mod library_page;
mod line_authors;
mod look;
mod macro_form;
mod markdown;
mod markdown_page;
mod merge_page;
mod minimap;
mod movement;
mod moving_form;
mod news;
mod notebook;
mod numbers_form;
mod outline;
mod own_library_form;
mod pages;
mod palette;
mod parcel_form;
mod pdf_page;
mod peek_form;
mod pictures;
mod preferences;
mod print_form;
mod profiler;
mod program_form;
mod project_form;
mod project_settings;
mod repository_form;
mod ruler;
mod save_file;
mod search_panel;
mod session;
mod settings_view;

mod members_form;
mod second_view;
mod setup;
mod sheet;
mod shortcut_settings;
mod sides;
mod signature_form;
mod snippet_form;
mod snippet_settings;
mod snippets;
mod sound;
mod speed_panel;
mod spelling;
mod spoken;
mod start_page;
mod sticky;
mod sync;
mod sync_form;
mod table_page;
mod task_form;
mod terminal_view;
mod test_form;
mod test_signs;
mod tests_panel;
mod tidy_form;
mod todo_panel;
mod together;
mod together_form;
mod topics;
mod tour;
mod tree_page;
mod try_panel;
mod tutorial;
mod type_layout;
mod updates;
mod vim;
mod walk;
mod widgets;
mod workbench;

use clover_build::places;
use gpui_kit::component::{Root, TitleBar};
use gpui_kit::{prelude::*, *};

fn main() {
    places::prepare();
    cant_start::watch();
    let app = gpui_kit::application().with_assets(assets::Assets);
    // A Mac tells which files to open this way. It can be before there is a window.
    let (send, asked) = async_channel::unbounded();
    app.on_open_urls(move |urls| {
        let _ = send.try_send(urls);
    });
    app.run(|cx| {
        gpui_kit::init(cx);
        markdown::start();
        fonts::load(cx);
        cx.set_global(document::Stores::new());
        let problems = preferences::start(cx);
        snippets::start(cx);
        spelling::start(cx);
        let bounds = Bounds::centered(None, size(px(1360.), px(860.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(520.), px(360.))),
            app_id: Some("clover-notebook".into()),
            ..TitleBar::window_options()
        };
        let window = cx.open_window(options, |window, cx| {
            window.set_window_title("Clover Notebook");
            let workbench = cx.new(|cx| workbench::Workbench::new(problems, window, cx));
            workbench::listen(window.window_handle(), workbench.downgrade(), cx);
            workbench::open_when_asked(asked, workbench.downgrade(), window, cx);
            cx.new(|cx| Root::new(workbench, window, cx))
        });
        cx.spawn(async move |cx| match window.await {
            Ok(_) => cant_start::is_open(),
            Err(error) => {
                let details = format!("{error:#}");
                let work = async move { cant_start::give_up(&details) };
                cx.background_executor().spawn(work).await
            }
        })
        .detach();
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
}
