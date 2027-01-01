//! Explicit plain TSV to local clipboard table. Never evaluate formulas,
//! import source markup, or embed a URL, style, script or remote resource.
use clipd_capture::WriteContent;
use clipd_core::Kind;
use tauri::AppHandle;

fn table(text: &str) -> Option<String> {
    if text.len() > 65_536 || text.contains(['"', '\0']) {
        return None;
    }
    let mut rows = text.lines().peekable();
    let width = rows.peek()?.split('\t').count();
    if !(2..=64).contains(&width) {
        return None;
    }
    let mut html = String::from("<table><tbody>");
    for (i, row) in rows.enumerate() {
        if i >= 500 || row.split('\t').count() != width {
            return None;
        }
        html.push_str("<tr>");
        for cell in row.split('\t') {
            if cell.chars().any(char::is_control)
                || cell.trim_start().starts_with(['=', '+', '-', '@'])
            {
                return None;
            }
            html.push_str("<td>");
            for ch in cell.chars() {
                match ch {
                    '<' => html.push_str("&lt;"),
                    '>' => html.push_str("&gt;"),
                    '&' => html.push_str("&amp;"),
                    _ => html.push(ch),
                }
            }
            html.push_str("</td>");
        }
        html.push_str("</tr>");
    }
    html.push_str("</tbody></table>");
    Some(html)
}

#[tauri::command]
pub async fn copy_table(app: AppHandle, id: String, revision: i64) -> Result<(), String> {
    let p = crate::commands::pipeline(&app)?;
    crate::commands::blocking(move || {
        let clip = p
            .store()
            .get(&id)
            .map_err(|_| "Cannot load selection")?
            .ok_or("Selection unavailable")?;
        let text = clip.text.as_deref().ok_or("Text unavailable")?;
        if clip.summary.masked
            || matches!(
                clip.summary.kind,
                Kind::Sensitive | Kind::Image | Kind::File
            )
            || clip.summary.last_seen_at != revision
            || clipd_core::classify_text(text).kind == Kind::Sensitive
        {
            return Err("Selection unavailable. Reopen it.".into());
        }
        let html =
            table(text).ok_or("Use plain text for unsupported tables or formula-like cells.")?;
        crate::reuse::write(&id, crate::reuse::Fingerprint::text(text), || {
            clipd_capture::write_clip(WriteContent::Text {
                text,
                html: Some(&html),
            })
        })
        .map_err(|_| "Could not copy the table".into())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tables_preserve_empty_cells_and_escape_markup() {
        let html = table("A&B\t<img src=x>\r\n中文\t\r\n").unwrap();
        assert_eq!(
            html,
            "<table><tbody><tr><td>A&amp;B</td><td>&lt;img src=x&gt;</td></tr><tr><td>中文</td><td></td></tr></tbody></table>"
        );
        let bytes = clipd_capture::cfhtml::build(&html);
        assert_eq!(clipd_capture::cfhtml::parse(&bytes), Some(html));
    }

    #[test]
    fn unsupported_tables_do_not_emit_markup() {
        for value in [
            "one", "a\tb\nc", "a\t\"b\"", "a\t =cmd", "a\t@cmd", "a\t+sum", "a\t-f", "a\tb\rc",
        ] {
            assert!(table(value).is_none());
        }
        assert!(table(&"a\tb\n".repeat(501)).is_none());
        assert!(table(&"a\t".repeat(64)).is_none());
        assert!(table(&format!("a\t{}", "b".repeat(65535))).is_none());
    }
}
