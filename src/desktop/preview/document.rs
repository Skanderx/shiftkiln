//! Prepare an untrusted comparison as an offline document. WebKit never
//! receives a local URL, a base path, or permission to walk the worktree.
use crate::design::{Source, document_path, file_name};
use base64::prelude::{BASE64_STANDARD, Engine as _};
use html5ever::{parse_document, serialize, tendril::TendrilSink};
use markup5ever_rcdom::{Handle, NodeData, RcDom, SerializableHandle};
use std::{
    ffi::CString,
    fs::{File, OpenOptions},
    io::Read,
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::fs::{MetadataExt, OpenOptionsExt},
    },
    path::Path,
};

const MAX_HTML: usize = 256 * 1024;
const MAX_IMAGES: usize = 2 * 1024 * 1024;
const POLICY: &str = r#"<!doctype html><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src data:; script-src 'none'; form-action 'none'; base-uri 'none'; frame-src 'none'; object-src 'none'; connect-src 'none'"><meta name="referrer" content="no-referrer"><style>body{overflow-wrap:anywhere;font-family:system-ui}img,svg{max-width:100%}</style>"#;

fn child(parent: &File, name: &str, directory: bool) -> Option<File> {
    if !file_name(name) {
        return None;
    }
    let name = CString::new(name).ok()?;
    let flags = libc::O_RDONLY
        | libc::O_CLOEXEC
        | libc::O_NOFOLLOW
        | libc::O_NONBLOCK
        | if directory { libc::O_DIRECTORY } else { 0 };
    // SAFETY: both descriptors and the C string stay live for openat. Opening
    // one component at a time prevents path swaps through directory symlinks.
    let fd = unsafe { libc::openat(parent.as_raw_fd(), name.as_ptr(), flags) };
    if fd < 0 {
        return None;
    }
    // SAFETY: a successful openat transfers this fresh descriptor to us.
    Some(unsafe { File::from_raw_fd(fd) })
}

fn read(parent: &File, name: &str, limit: usize) -> Option<Vec<u8>> {
    let file = child(parent, name, false)?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.nlink() != 1 || meta.len() > limit as u64 {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() <= limit).then_some(bytes)
}

struct Assets {
    parent: Option<File>,
    remaining: usize,
}

impl Assets {
    fn image(&mut self, name: &str) -> Option<String> {
        let name = name.strip_prefix("./").unwrap_or(name);
        if ["png", "jpeg", "webp", "gif", "svg+xml"]
            .iter()
            .any(|format| name.starts_with(&format!("data:image/{format};base64,")))
        {
            return Some(name.to_owned());
        }
        let mime = match name.rsplit_once('.')?.1 {
            "svg" => "svg+xml",
            "png" => "png",
            "jpg" | "jpeg" => "jpeg",
            "webp" => "webp",
            "gif" => "gif",
            _ => return None,
        };
        let bytes = read(self.parent.as_ref()?, name, self.remaining)?;
        self.remaining = self.remaining.checked_sub(bytes.len())?;
        Some(format!(
            "data:image/{mime};base64,{}",
            BASE64_STANDARD.encode(bytes)
        ))
    }
}

// Keep standard layout markup and CSS-only controls. No scripts, subframes,
// editable fields, forms, preload hints, event handlers or outbound links.
fn sanitize(root: &Handle, assets: &mut Assets, depth: u8) -> Option<()> {
    if depth > 64 {
        return None;
    }
    let mut children = root.children.borrow_mut();
    children.retain(|node| {
        let NodeData::Element { name, attrs, .. } = &node.data else {
            return matches!(node.data, NodeData::Text { .. });
        };
        let tag = name.local.as_ref();
        if !matches!(
            tag,
            "html"
                | "head"
                | "body"
                | "style"
                | "main"
                | "article"
                | "section"
                | "aside"
                | "nav"
                | "header"
                | "footer"
                | "div"
                | "span"
                | "p"
                | "h1"
                | "h2"
                | "h3"
                | "h4"
                | "h5"
                | "h6"
                | "b"
                | "strong"
                | "em"
                | "i"
                | "small"
                | "br"
                | "hr"
                | "s"
                | "u"
                | "mark"
                | "sub"
                | "sup"
                | "time"
                | "code"
                | "pre"
                | "kbd"
                | "blockquote"
                | "ol"
                | "ul"
                | "li"
                | "dl"
                | "dt"
                | "dd"
                | "table"
                | "caption"
                | "thead"
                | "tbody"
                | "tfoot"
                | "tr"
                | "th"
                | "td"
                | "colgroup"
                | "col"
                | "figure"
                | "figcaption"
                | "img"
                | "a"
                | "details"
                | "summary"
                | "label"
                | "button"
                | "input"
                | "meter"
                | "progress"
                | "svg"
                | "g"
                | "rect"
                | "circle"
                | "line"
                | "ellipse"
                | "path"
                | "polygon"
                | "polyline"
                | "text"
                | "tspan"
        ) {
            return false;
        }
        let mut attrs = attrs.borrow_mut();
        if tag == "input"
            && !attrs.iter().any(|a| {
                a.name.local.as_ref() == "type" && matches!(a.value.as_ref(), "radio" | "checkbox")
            })
        {
            return false;
        }
        attrs.retain_mut(|a| {
            if !a.name.ns.is_empty() {
                return false;
            }
            match a.name.local.as_ref() {
                "href" => tag == "a" && a.value.starts_with('#'),
                "src" if tag == "img" => {
                    let Some(data) = assets.image(a.value.as_ref()) else {
                        return false;
                    };
                    a.value = data.into();
                    true
                }
                "id" | "style" | "class" | "role" | "title" | "dir" | "lang" | "alt" | "hidden"
                | "aria-label" | "aria-labelledby" | "aria-hidden" | "aria-selected"
                | "aria-pressed" | "aria-expanded" | "type" | "name" | "open" | "checked"
                | "disabled" | "for" | "colspan" | "rowspan" | "value" | "max" | "width"
                | "height" | "viewBox" | "d" | "transform" | "x" | "y" | "cx" | "cy" | "r"
                | "rx" | "ry" | "x1" | "x2" | "y1" | "y2" | "points" | "fill" | "stroke"
                | "stroke-width" | "opacity" => true,
                key => key.starts_with("data-"),
            }
        });
        true
    });
    for node in children.iter() {
        sanitize(node, assets, depth + 1)?;
    }
    Some(())
}

pub(super) fn load(root: &Path, source: Source<'_>) -> Option<String> {
    let (html, parent) = match source {
        Source::Inline(text) => (std::borrow::Cow::Borrowed(text), None),
        Source::File(path) => {
            if !document_path(path) {
                return None;
            }
            let mut parent = OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
                .open(root)
                .ok()?;
            let mut parts = path.split('/');
            let name = parts.next_back()?;
            for dir in parts {
                parent = child(&parent, dir, true)?;
            }
            let text = String::from_utf8(read(&parent, name, MAX_HTML)?).ok()?;
            (std::borrow::Cow::Owned(text), Some(parent))
        }
    };
    if html.len() > MAX_HTML || html.trim().is_empty() || html.matches('<').count() > 4096 {
        return None;
    }
    let dom = parse_document(RcDom::default(), Default::default()).one(html.as_ref());
    sanitize(
        &dom.document,
        &mut Assets {
            parent,
            remaining: MAX_IMAGES,
        },
        0,
    )?;
    let mut bytes = POLICY.as_bytes().to_vec();
    serialize(
        &mut bytes,
        &SerializableHandle::from(dom.document.clone()),
        Default::default(),
    )
    .ok()?;
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};
    #[test]
    fn script_navigation_upload_and_remote_assets_are_removed() {
        let html = r##"<!doctype html><html><head><meta http-equiv="refresh" content="0;url=https://example.org"><style>div{color:teal}</style></head>
        <body onload="alert(1)"><script>alert(2)</script><iframe srcdoc="bad"></iframe>
        <input type=file><img src="https://example.org/x" srcset="evil">
        <a href="javascript:alert(3)">Text</a><link rel="prefetch" href="https://example.org">
        <a href="#a">A</a><details open><summary id="a">Choose</summary><div>B</div></details>
        <input type=radio id=b name=view checked><label for=b>B</label></body></html>"##;
        let page = load(Path::new("."), Source::Inline(html)).unwrap();
        assert!(page.contains("default-src 'none'"));
        for bad in [
            "onload",
            "alert(",
            "<iframe",
            "https:",
            "srcset",
            "type=\"file\"",
            "refresh",
            "prefetch",
        ] {
            assert!(!page.contains(bad), "{bad}: {page}");
        }
        for good in [
            "div{color:teal}",
            "href=\"#a\"",
            "<summary",
            "type=\"radio\"",
            "<label",
        ] {
            assert!(page.contains(good), "{good}: {page}");
        }
    }

    #[test]
    fn worktree_images_are_embedded_only_from_regular_sibling_files() {
        let root = tempfile::tempdir().unwrap();
        let parent = root.path();
        let docs = parent.join("docs");
        fs::create_dir(&docs).unwrap();
        fs::write(docs.join("a.svg"), "<svg/>").unwrap();
        fs::write(parent.join("private.svg"), "private").unwrap();
        symlink("../private.svg", docs.join("b.svg")).unwrap();
        fs::hard_link(parent.join("private.svg"), docs.join("c.svg")).unwrap();
        fs::write(docs.join("index.html"), r#"<img src="a.svg"><img src="b.svg"><img src="c.svg"><img src="../private.svg"><img src="/etc/passwd">"#).unwrap();
        let page = load(parent, Source::File("docs/index.html")).unwrap();
        assert_eq!(page.matches("data:image/svg+xml;base64,").count(), 1);
        assert!(page.contains("PHN2Zy8+"));
        assert!(!page.contains("cHJpdmF0ZQ=="));
        assert!(!page.contains("private.svg"));
        assert!(!page.contains("passwd"));
        assert!(
            !load(parent, Source::Inline("<img src='private.svg'>"))
                .unwrap()
                .contains("cHJpdmF0ZQ==")
        );
    }

    #[test]
    fn unsafe_or_unbounded_documents_fail_closed() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path();
        fs::create_dir(p.join("docs")).unwrap();
        fs::write(p.join("docs/a.html"), "example").unwrap();
        symlink("docs", p.join("link")).unwrap();
        symlink("docs/a.html", p.join("linked.html")).unwrap();
        for path in [
            "link/a.html",
            "linked.html",
            "docs/../docs/a.html",
            "/docs/a.html",
            "missing.html",
        ] {
            assert!(load(p, Source::File(path)).is_none(), "{path}");
        }
        assert!(load(p, Source::Inline(&"a".repeat(300_000))).is_none());
        assert!(load(p, Source::Inline(&"<div>".repeat(300))).is_none());
    }
}
