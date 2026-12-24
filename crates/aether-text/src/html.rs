//! Writes HTML from the blocks of `md::parse`, without dependencies. `fragment` gives a piece of HTML (for the
//! clipboard), `document` wraps it into a complete file.
#![allow(dead_code)]

use crate::md::{Block, Callout, Marker, Span, BOLD, CODE, ITALIC, LINK, STRIKE};

/// Escapes HTML's special characters.
pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            _ => o.push(c),
        }
    }
    o
}

fn spans(out: &mut String, sp: &[Span]) {
    for s in sp {
        let mut t = esc(&s.text);
        if s.flags & CODE != 0 {
            t = format!("<code>{t}</code>");
        }
        if s.flags & ITALIC != 0 {
            t = format!("<em>{t}</em>");
        }
        if s.flags & BOLD != 0 {
            t = format!("<strong>{t}</strong>");
        }
        if s.flags & LINK != 0 {
            t = format!("<span class=\"link\">{t}</span>");
        }
        if s.flags & STRIKE != 0 {
            t = format!("<del>{t}</del>");
        }
        out.push_str(&t);
    }
}

fn cells(out: &mut String, tag: &str, row: &[Vec<Span>]) {
    out.push_str("<tr>");
    for c in row {
        out.push_str(&format!("<{tag}>"));
        spans(out, c);
        out.push_str(&format!("</{tag}>"));
    }
    out.push_str("</tr>\n");
}

/// HTML without <html> and <style>. Items in a row are joined into one <ul>/<ol>.
pub fn fragment(blocks: &[Block]) -> String {
    let mut o = String::new();
    // The list that is open now: Some(true) = ol, Some(false) = ul.
    let mut open: Option<bool> = None;
    for b in blocks {
        let want = match b {
            Block::Li { marker: Marker::Num(_), .. } => Some(true),
            Block::Li { .. } => Some(false),
            _ => None,
        };
        if open != want {
            if let Some(ord) = open {
                o.push_str(if ord { "</ol>\n" } else { "</ul>\n" });
            }
            if let Some(ord) = want {
                o.push_str(if ord { "<ol>\n" } else { "<ul>\n" });
            }
            open = want;
        }
        match b {
            Block::H { level, spans: sp } => {
                let l = (*level).clamp(1, 6);
                o.push_str(&format!("<h{l}>"));
                spans(&mut o, sp);
                o.push_str(&format!("</h{l}>\n"));
            }
            Block::P(sp) => {
                o.push_str("<p>");
                spans(&mut o, sp);
                o.push_str("</p>\n");
            }
            Block::Li { depth, marker, spans: sp } => {
                let pad = *depth as f32 * 1.5;
                let cls = match marker {
                    Marker::Task(true) => " class=\"task done\"",
                    Marker::Task(false) => " class=\"task\"",
                    _ => "",
                };
                o.push_str(&format!("<li{cls} style=\"margin-left:{pad}em\">"));
                match marker {
                    Marker::Task(done) => {
                        o.push_str(if *done { "<input type=\"checkbox\" disabled checked> " } else { "<input type=\"checkbox\" disabled> " });
                    }
                    _ => {}
                }
                spans(&mut o, sp);
                o.push_str("</li>\n");
            }
            Block::Quote(sp) => {
                o.push_str("<blockquote>");
                spans(&mut o, sp);
                o.push_str("</blockquote>\n");
            }
            Block::Callout { kind, spans: sp } => {
                let (cls, label) = match kind {
                    Callout::Note => ("note", "Note"),
                    Callout::Tip => ("tip", "Tip"),
                    Callout::Warning => ("warning", "Warning"),
                };
                o.push_str(&format!("<blockquote class=\"callout {cls}\"><p><strong>{label}</strong><br>"));
                spans(&mut o, sp);
                o.push_str("</p></blockquote>\n");
            }
            Block::Code { lang, lines } => {
                let cls = if lang.is_empty() { String::new() } else { format!(" class=\"language-{}\"", esc(lang)) };
                let body = esc(&lines.join("\n"));
                o.push_str(&format!("<pre><code{cls}>{body}</code></pre>\n"));
            }
            Block::Table { head, rows } => {
                o.push_str("<table>\n<thead>");
                cells(&mut o, "th", head);
                o.push_str("</thead>\n<tbody>\n");
                for r in rows {
                    cells(&mut o, "td", r);
                }
                o.push_str("</tbody>\n</table>\n");
            }
            Block::Img { alt, src } => {
                o.push_str("<p><img src=\"");
                o.push_str(&esc(src.trim_matches(['<', '>'])));
                o.push_str("\" alt=\"");
                o.push_str(&esc(alt));
                o.push_str("\"></p>\n");
            }
            Block::Rule => o.push_str("<hr>\n"),
            Block::Gap => {}
        }
    }
    if let Some(ord) = open {
        o.push_str(if ord { "</ol>\n" } else { "</ul>\n" });
    }
    o
}

/// A complete HTML file with a short style sheet and a title.
pub fn document(title: &str, blocks: &[Block]) -> String {
    format!(
        "<!DOCTYPE html>\n<html lang=\"id\">\n<head>\n<meta charset=\"utf-8\">\n<title>{}</title>\n\
<style>\n\
body{{max-width:760px;margin:40px auto;padding:0 24px;font:16px/1.65 Georgia,\"Segoe UI\",serif;color:#222;}}\n\
h1,h2,h3,h4,h5,h6{{line-height:1.25;margin:1.4em 0 .5em;}}\n\
code{{font:90% Consolas,monospace;background:#f2f2f2;padding:1px 4px;border-radius:3px;}}\n\
pre{{background:#f6f6f6;padding:12px 14px;border-radius:6px;overflow:auto;}}\n\
pre code{{background:none;padding:0;}}\n\
blockquote{{margin:1em 0;padding:.2em 1em;border-left:4px solid #bbb;color:#555;}}\n\
.callout.note{{border-color:#3b82f6;}} .callout.tip{{border-color:#16a34a;}} .callout.warning{{border-color:#d97706;}}\n\
table{{border-collapse:collapse;margin:1em 0;}} th,td{{border:1px solid #ccc;padding:6px 10px;}} th{{background:#f2f2f2;}}\n\
li.task{{list-style:none;}} hr{{border:0;border-top:1px solid #ddd;margin:2em 0;}}\n\
</style>\n</head>\n<body>\n{}</body>\n</html>\n",
        esc(title),
        fragment(blocks)
    )
}
