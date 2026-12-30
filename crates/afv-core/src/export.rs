//! Texte in andere Dateitypen umwandeln: HTML, Markdown und reiner Text.

use crate::text;

/// Ziel einer Umwandlung.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To {
    Text,
    Html,
    Markdown,
}

/// `<`, `>`, `&` und `"` für HTML.
fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
    out
}

/// Vollständige Seite, hell und dunkel lesbar.
fn page(title: &str, body: &str) -> String {
    format!(
        "<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n<title>{}</title>\n<style>\n:root {{ color-scheme: light dark }}\nbody {{ font: 16px/1.5 \"Segoe UI\", sans-serif; max-width: 60em; margin: 2em auto; padding: 0 1em }}\npre {{ white-space: pre-wrap; font: 14px/1.4 Consolas, monospace }}\ntable {{ border-collapse: collapse }}\nth, td {{ border: 1px solid gray; padding: .3em .6em; text-align: left }}\n</style>\n</head>\n<body>\n{body}\n</body>\n</html>\n",
        escape(title)
    )
}

/// Text einer Datei umwandeln; `ext` = ihre Endung, `title` = Titel der Seite. None = nicht möglich.
pub fn convert(ext: &str, title: &str, bytes: &[u8], to: To) -> Option<String> {
    if ext == "rtf" {
        let html = crate::rtf::to_html(bytes);
        return match to {
            To::Text => Some(html_text(&html)),
            _ => None,
        };
    }
    let s = text::decode(bytes);
    let table = matches!(ext, "csv" | "tsv");
    Some(match (ext, to) {
        ("md" | "markdown" | "mdown" | "mkd", To::Text) => markdown_text(&s),
        ("md" | "markdown" | "mdown" | "mkd", To::Html) => page(title, &markdown_html(&s)),
        (_, To::Html) if table => page(title, &rows_html(&rows(&s, ext))),
        (_, To::Markdown) if table => rows_markdown(&rows(&s, ext)),
        ("html" | "htm" | "xhtml", To::Text) => html_text(&s),
        ("html" | "htm" | "xhtml", _) | (_, To::Markdown) => return None,
        (_, To::Text) => s,
        (_, To::Html) => page(title, &format!("<pre>{}</pre>", escape(&s))),
    })
}

/// Startet der Verweis ein Skript?
fn scripted(url: &str) -> bool {
    let s: String = url.chars().filter(|c| !c.is_whitespace() && !c.is_control()).take(12).collect::<String>().to_ascii_lowercase();
    ["javascript:", "vbscript:", "data:"].iter().any(|p| s.starts_with(p))
}

fn markdown_html(s: &str) -> String {
    use pulldown_cmark::{Event, Options, Parser, Tag};
    let opts = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    // Eingebettetes HTML bleibt Text: Es könnte Skripte enthalten.
    let events = Parser::new_ext(s, opts).map(|e| match e {
        Event::Html(h) | Event::InlineHtml(h) => Event::Text(h),
        // Ebenso Verweise, die Skripte starten.
        Event::Start(Tag::Link { link_type, dest_url, title, id }) if scripted(&dest_url) => Event::Start(Tag::Link { link_type, dest_url: "#".into(), title, id }),
        e => e,
    });
    let mut out = String::new();
    pulldown_cmark::html::push_html(&mut out, events);
    out
}

/// Markdown ohne Auszeichnung, wie es angezeigt wird.
fn markdown_text(s: &str) -> String {
    let mut out = String::new();
    for p in &text::markdown(s).paras {
        if !out.is_empty() {
            out.push('\n');
            if p.space_before >= 8.0 {
                out.push('\n');
            }
        }
        out.push_str(&" ".repeat((p.indent / 11.0) as usize));
        out.push_str(if p.rule { "----------" } else { &p.text });
    }
    out.push('\n');
    out
}

/// Zeilen einer Tabelle; Trennzeichen ist das häufigste der ersten Zeile, Felder in `"` dürfen es enthalten.
fn rows(s: &str, ext: &str) -> Vec<Vec<String>> {
    let first = s.lines().next().unwrap_or_default();
    let sep = if ext == "tsv" { '\t' } else { [';', ',', '\t'].into_iter().rev().max_by_key(|c| first.matches(*c).count()).unwrap_or(',') };
    let (mut out, mut row, mut cell, mut quoted) = (Vec::new(), Vec::new(), String::new(), false);
    let mut it = s.trim_start_matches('\u{feff}').chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '"' if quoted && it.peek() == Some(&'"') => {
                cell.push('"');
                it.next();
            }
            '"' if quoted || cell.is_empty() => quoted = !quoted,
            '\r' if !quoted => {}
            '\n' if !quoted => {
                row.push(std::mem::take(&mut cell));
                out.push(std::mem::take(&mut row));
            }
            c if c == sep && !quoted => row.push(std::mem::take(&mut cell)),
            c => cell.push(c),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        out.push(row);
    }
    out
}

fn rows_html(rows: &[Vec<String>]) -> String {
    let mut out = String::from("<table>\n");
    for (i, r) in rows.iter().enumerate() {
        let tag = if i == 0 { "th" } else { "td" };
        out.push_str("<tr>");
        for c in r {
            out.push_str(&format!("<{tag}>{}</{tag}>", escape(c).replace('\n', "<br>")));
        }
        out.push_str("</tr>\n");
    }
    out + "</table>"
}

fn rows_markdown(rows: &[Vec<String>]) -> String {
    let n = rows.iter().map(Vec::len).max().unwrap_or(0);
    let mut out = String::new();
    for (i, r) in rows.iter().enumerate() {
        out.push('|');
        for k in 0..n {
            let c = r.get(k).map_or("", |c| c.trim());
            out.push_str(&format!(" {} |", c.replace('\\', "\\\\").replace('|', "\\|").replace('\n', "<br>")));
        }
        out.push('\n');
        if i == 0 {
            out.push_str(&format!("|{}\n", " --- |".repeat(n)));
        }
    }
    out
}

/// HTML grob als Text (Absätze und Zeilenumbrüche, häufige Entities).
pub fn html_text(h: &str) -> String {
    // Gleich lang wie `h`, die Stellen passen also zusammen.
    let low = h.to_ascii_lowercase();
    let mut s = String::new();
    let mut at = 0;
    while let Some(i) = h[at..].find('<').map(|i| at + i) {
        s.push_str(&h[at..i]);
        let tag = &low[i..];
        let past = |end: &str| tag.find(end).map_or(h.len(), |j| i + j + end.len());
        // Bis zum Ende-Tag gehört nichts zum Text.
        let skip = [("<!--", "-->"), ("<style", "</style>"), ("<script", "</script>"), ("<head>", "</head>"), ("<head ", "</head>")];
        if let Some((_, end)) = skip.iter().find(|(a, _)| tag.starts_with(a)) {
            at = past(end);
            continue;
        }
        if ["<br", "</p", "</div", "</tr", "</li", "</h1", "</h2", "</h3", "</h4", "</h5", "</h6"].iter().any(|t| tag.starts_with(t)) {
            s.push('\n');
        }
        if ["</td", "</th"].iter().any(|t| tag.starts_with(t)) {
            s.push('\t');
        }
        at = past(">");
    }
    s.push_str(&h[at..]);
    let lines: Vec<String> = entities(&s).lines().map(|l| l.trim_end().to_string()).collect();
    let mut out = lines.join("\n");
    while out.contains("\n\n\n") {
        out = out.replace("\n\n\n", "\n\n");
    }
    out.trim().to_string()
}

fn entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.char_indices().take(12).find(|(_, c)| *c == ';').map(|(k, _)| k);
        let name = end.map(|e| &rest[1..e]);
        let c = name.and_then(|n| match n {
            "nbsp" => Some(' '),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "amp" => Some('&'),
            "auml" => Some('ä'),
            "ouml" => Some('ö'),
            "uuml" => Some('ü'),
            "Auml" => Some('Ä'),
            "Ouml" => Some('Ö'),
            "Uuml" => Some('Ü'),
            "szlig" => Some('ß'),
            "euro" => Some('€'),
            "ndash" => Some('–'),
            "mdash" => Some('—'),
            n => {
                let n = n.strip_prefix('#')?;
                let code = n.strip_prefix(['x', 'X']).map_or_else(|| n.parse().ok(), |h| u32::from_str_radix(h, 16).ok())?;
                char::from_u32(code)
            }
        });
        match (c, end) {
            (Some(c), Some(e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conv(ext: &str, s: &str, to: To) -> String {
        convert(ext, "T", s.as_bytes(), to).unwrap()
    }

    #[test]
    fn tables() {
        let s = "Name;Ort\n\"Meier; A\";\"a \"\"b\"\"|c\"\n";
        assert_eq!(conv("csv", s, To::Markdown), "| Name | Ort |\n| --- | --- |\n| Meier; A | a \"b\"\\|c |\n");
        assert!(conv("csv", s, To::Html).contains("<tr><th>Name</th><th>Ort</th></tr>\n<tr><td>Meier; A</td>"));
        assert_eq!(rows("a,b\r\nc,d", "csv"), [["a", "b"], ["c", "d"]]);
    }

    #[test]
    fn markdown_out() {
        let h = conv("md", "# Titel\n\n**fett** <script>x</script>", To::Html);
        assert!(h.contains("<h1>Titel</h1>") && h.contains("<strong>fett</strong>") && !h.contains("<script>"));
        assert!(conv("md", "[x](JavaScript:alert)", To::Html).contains("href=\"#\""));
        assert_eq!(conv("md", "# Titel\n\n**fett** und *schräg*", To::Text), "Titel\n\nfett und schräg\n");
    }

    #[test]
    fn html_to_text() {
        let s = "<html><head><title>x</title></head><body><p>A &amp; B</p><script>if (a<b) {}</script><p>&uuml;&#8364;&unbekannt;</p></body>";
        assert_eq!(conv("html", s, To::Text), "A & B\nü€&unbekannt;");
        assert!(conv("txt", "a<b", To::Html).contains("<pre>a&lt;b</pre>"));
        assert!(convert("html", "T", b"", To::Markdown).is_none());
    }
}
