//! A design question is still a normal BLOCKED question on disk and on the CLI.
//! The app can display its optional HTML without changing the reply protocol.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Source<'a> {
    Inline(&'a str),
    File(&'a str),
}

pub(crate) fn file_name(component: &str) -> bool {
    !component.is_empty()
        && component.len() <= 128
        && !component.starts_with('.')
        && component
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

pub(crate) fn document_path(path: &str) -> bool {
    path.ends_with(".html") && path.len() <= 512 && path.split('/').all(file_name)
}

/// Look only at whole lines. Ordinary Markdown, including incomplete examples,
/// remains readable if no complete comparison is present.
pub(crate) fn split(text: &str) -> Option<(Source<'_>, String)> {
    let mut rest = text;
    while !rest.is_empty() {
        let before = &text[..text.len() - rest.len()];
        let (line, tail) = rest.split_once('\n').unwrap_or((rest, ""));
        let line = line.trim();
        rest = tail;
        let source = if line.eq_ignore_ascii_case("```html") {
            let (html, after) = tail.split_once("\n```")?;
            if html.trim().is_empty() || !(after.is_empty() || after.starts_with('\n')) {
                return None;
            }
            rest = after;
            Source::Inline(html.trim())
        } else {
            let link = line
                .strip_prefix('[')
                .and_then(|s| s.split_once("]("))
                .and_then(|(_, path)| path.strip_suffix(')'));
            let Some(path) = line
                .strip_prefix("PREVIEW:")
                .map(str::trim)
                .or(link)
                .filter(|path| document_path(path))
            else {
                continue;
            };
            Source::File(path)
        };
        let notes = [before.trim(), rest.trim()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n");
        return Some((source, notes));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preview_does_not_consume_the_question_or_the_recommendation() {
        let text = "Which layout?\n\n```html\n<main>A or B</main>\n```\nI recommend B.";
        let (source, notes) = split(text).unwrap();
        assert_eq!(source, Source::Inline("<main>A or B</main>"));
        assert_eq!(notes, "Which layout?\n\nI recommend B.");
        let (source, notes) =
            split("Choose a view?\n[Compare](docs/interface-options/index.html)\n\nA or B")
                .unwrap();
        assert_eq!(source, Source::File("docs/interface-options/index.html"));
        assert_eq!(notes, "Choose a view?\n\nA or B");
        assert_eq!(
            split("Question?\nPREVIEW: docs/a.html").unwrap().0,
            Source::File("docs/a.html")
        );
    }

    #[test]
    fn ordinary_questions_remote_links_and_shortened_html_stay_plain_text() {
        for text in [
            "Which layout?\n1. A\n2. B",
            "Which?\n```html\n<p>truncated",
            "Which?\n```js\nalert(1)\n```",
            "Which?\n[Read](https://example.org/view.html)",
            "Which?\n[Read](file:///etc/passwd)",
            "Which?\nPREVIEW: ../outside.html",
            "Which?\nPREVIEW: /etc/example.html",
            "Which?\nPREVIEW: .git/local.html",
        ] {
            assert_eq!(split(text), None, "{text}");
        }
    }
}
