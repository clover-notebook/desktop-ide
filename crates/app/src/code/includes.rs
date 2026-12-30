//! Finds the headers of an open file that nothing needs, with what clangd knows about its
//! names and the options that compile it.

use clover_language::origins::origins;
use clover_toolchain::includes::{Name, Question, Tidied, tidy};
use clover_toolchain::language;
use clover_words::t;
use gpui_kit::*;

use super::macros::flags_for;
use super::{Asked, Code};
use crate::document::Document;

impl Code {
    pub fn tidy_includes(
        &self,
        asked: Asked,
        document: &Entity<Document>,
        cx: &mut Context<Self>,
    ) -> Task<Result<Tidied, String>> {
        let document = document.read(cx);
        let language = language::of_source(&document.path);
        let (Some(setup), Some(language)) = (&self.setup, language) else {
            return Task::ready(Err(t("clangd isn't ready yet.").into()));
        };
        let (flags, folder) = flags_for(setup, &setup.compiler, &document.path, language);
        let question = Question {
            compiler: setup.compiler.clone(),
            language,
            flags,
            folder,
            path: document.path.clone(),
            text: document.source(cx),
            place: Self::place(setup).join("includes"),
        };
        let signs = self.outer_signs.clone();
        cx.spawn(async move |_, cx| {
            let names = origins(&asked.server, &signs, &asked.uri, &question.text).await?;
            let names: Vec<_> = names
                .into_iter()
                .map(|origin| Name {
                    word: origin.word,
                    header: origin.header,
                    places: origin.places,
                })
                .collect();
            let work = async move { tidy(&question, &names) };
            cx.background_executor().spawn(work).await
        })
    }
}
