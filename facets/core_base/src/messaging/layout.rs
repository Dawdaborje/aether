//! The company email frame the kernel puts around every email.
//!
//! Plugins send a fragment of HTML (or plain text); the kernel adds the company's letterhead
//! (logo or name), its signature and its footer, as set under Email in the settings, so every
//! message reads as coming from the company. A link with `class="button"` gets the button
//! colours. An `html` body that is already a whole document (`<html …>`) is sent as it is.
//!
//! The frame is built from tables with inline styles, which is what Outlook and other desktop
//! clients render reliably.

/// What the administrator chose. Blank or invalid values fall back to the defaults.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Brand {
    pub company_name: Option<String>,
    pub logo_url: Option<String>,
    pub signature: Option<String>,
    pub footer: Option<String>,
    pub accent_color: Option<String>,
    pub background_color: Option<String>,
    pub button_color: Option<String>,
    pub button_text_color: Option<String>,
}

/// The settings that hold each part of the [`Brand`].
pub const COMPANY_NAME: &str = "communications.email.company_name";
pub const LOGO_URL: &str = "communications.email.logo_url";
pub const SIGNATURE: &str = "communications.email.signature";
pub const FOOTER: &str = "communications.email.footer";
pub const ACCENT_COLOR: &str = "communications.email.accent_color";
pub const BACKGROUND_COLOR: &str = "communications.email.background_color";
pub const BUTTON_COLOR: &str = "communications.email.button_color";
pub const BUTTON_TEXT_COLOR: &str = "communications.email.button_text_color";

const FONT: &str = "Arial,Helvetica,sans-serif";

pub fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Escaped, with line breaks kept.
fn lines(value: &str) -> String {
    escape(value.trim()).replace("\r\n", "\n").replace('\n', "<br>")
}

fn filled(value: &Option<String>) -> Option<&str> {
    value.as_deref().map(str::trim).filter(|v| !v.is_empty())
}

/// `#rgb` or `#rrggbb` only: the value goes into a `style` attribute.
fn color(value: &Option<String>, default: &'static str) -> String {
    match filled(value) {
        Some(c)
            if c.starts_with('#')
                && matches!(c.len(), 4 | 7)
                && c[1..].chars().all(|ch| ch.is_ascii_hexdigit()) =>
        {
            c.to_string()
        }
        _ => default.to_string(),
    }
}

/// Plain text as HTML: blank lines make paragraphs, single newlines line breaks.
fn text_to_html(text: &str) -> String {
    text.replace("\r\n", "\n")
        .split("\n\n")
        .filter(|p| !p.trim().is_empty())
        .map(|p| format!("<p>{}</p>", lines(p)))
        .collect()
}

/// Every `<a class="button" …>label</a>` (with a `<p>` around it or not) as a table button: a
/// coloured cell around the link, which every client draws, Outlook included. CSS buttons
/// (`display:inline-block`, padding on a link, `border-radius`) are not.
fn buttons(html: &str, background: &str, text: &str) -> String {
    const CLASS: &str = "class=\"button\"";
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(class_at) = rest.find(CLASS) {
        // The `<a` that opens the tag holding the class, wherever the class sits among its attributes.
        let Some(at) = rest[..class_at].rfind("<a ").filter(|&at| !rest[at..class_at].contains('>')) else {
            out.push_str(&rest[..class_at + CLASS.len()]);
            rest = &rest[class_at + CLASS.len()..];
            continue;
        };
        let Some(open_end) = rest[class_at..].find('>').map(|i| class_at + i) else { break };
        let Some(close) = rest[open_end..].find("</a>").map(|i| open_end + i) else { break };
        let (mut from, mut to) = (at, close + "</a>".len());
        if rest[..from].ends_with("<p>") && rest[to..].starts_with("</p>") {
            from -= "<p>".len();
            to += "</p>".len();
        }
        out.push_str(&rest[..from]);
        out.push_str(&format!(
            "<table role=\"presentation\" cellpadding=\"0\" cellspacing=\"0\" border=\"0\"><tr><td style=\"padding:16px 0;\"><table role=\"presentation\" cellpadding=\"0\" cellspacing=\"0\" border=\"0\"><tr><td bgcolor=\"{background}\" style=\"padding:11px 24px;\">{} style=\"color:{text};font-family:{FONT};font-size:14px;text-decoration:none;\"><strong>{}</strong></a></td></tr></table></td></tr></table>",
            &rest[at..open_end],
            &rest[open_end + 1..close],
        ));
        rest = &rest[to..];
    }
    out.push_str(rest);
    out
}

/// The `html` to send: the body inside the company frame. `None` only when there is no body.
///
/// Built only from what email clients render reliably (checked against Mailpit's HTML check):
/// tables with `bgcolor` and `width` attributes, padding on cells, inline font styles. No CSS
/// backgrounds, margins, `max-width`, `display`, `border-radius`, spacer heights or `<body>`
/// (which HTML lets us leave out, and some clients strip).
pub fn render(brand: &Brand, text: Option<&str>, html: Option<&str>) -> Option<String> {
    if let Some(html) = html
        && html.to_ascii_lowercase().contains("<html")
    {
        return Some(html.to_string());
    }
    let inner = match (html, text) {
        (Some(html), _) => html.to_string(),
        (None, Some(text)) => text_to_html(text),
        (None, None) => return None,
    };
    let accent = color(&brand.accent_color, "#1f2937");
    let background = color(&brand.background_color, "#f3f4f6");
    let button = color(&brand.button_color, "#1f2937");
    let button_text = color(&brand.button_text_color, "#ffffff");
    let company = filled(&brand.company_name);
    let inner = buttons(&inner, &button, &button_text);

    let logo = filled(&brand.logo_url)
        .filter(|url| url.starts_with("https://") || url.starts_with("http://"));
    let letterhead = match (logo, company) {
        (Some(url), name) => format!(
            "<img src=\"{}\" alt=\"{}\" height=\"48\" border=\"0\">",
            escape(url),
            escape(name.unwrap_or(""))
        ),
        (None, Some(name)) => format!(
            "<span style=\"font-family:{FONT};font-size:20px;color:{accent};\"><strong>{}</strong></span>",
            escape(name)
        ),
        (None, None) => String::new(),
    };
    let header = format!(
        "<tr><td style=\"padding:{};border-bottom:3px solid {accent};\">{letterhead}</td></tr>\n",
        if letterhead.is_empty() { "0" } else { "22px 32px" }
    );
    // With no signature set, sign off on behalf of the company.
    let signature = match (filled(&brand.signature), company) {
        (Some(signature), _) => lines(signature),
        (None, Some(name)) => format!("Kind regards,<br>{}", escape(name)),
        (None, None) => String::new(),
    };
    let signature = if signature.is_empty() {
        String::new()
    } else {
        format!("<p><br>{signature}</p>")
    };
    let footer_lines: Vec<String> = [
        company.map(|name| format!("<strong>{}</strong>", escape(name))),
        filled(&brand.footer).map(lines),
    ]
    .into_iter()
    .flatten()
    .collect();
    let footer = if footer_lines.is_empty() {
        String::new()
    } else {
        format!(
            "<tr><td bgcolor=\"#fafafa\" style=\"padding:18px 32px;border-top:1px solid #e5e7eb;font-family:{FONT};font-size:11px;color:#6b7280;\">{}</td></tr>\n",
            footer_lines.join("<br>")
        )
    };

    Some(format!(
        r##"<!DOCTYPE html>
<html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"></head>
<table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0" bgcolor="{background}">
<tr><td align="center" style="padding:24px 12px;">
<table role="presentation" width="600" cellpadding="0" cellspacing="0" border="0" bgcolor="#ffffff">
{header}<tr><td style="padding:12px 32px 28px;font-family:{FONT};font-size:14px;color:#1f2937;">
{inner}
{signature}
</td></tr>
{footer}</table>
</td></tr>
</table>
</html>"##
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_escaped_into_paragraphs_inside_the_frame() {
        let html = render(&Brand::default(), Some("Hi <Ann>\nline\n\nBye"), None).unwrap();
        assert!(html.contains("<p>Hi &lt;Ann&gt;<br>line</p><p>Bye</p>"), "{html}");
        assert!(html.contains("#f3f4f6"));
        assert!(!html.contains("Kind regards"), "no company, no sign-off");
    }

    #[test]
    fn the_company_name_heads_signs_and_footers_the_email() {
        let brand = Brand {
            company_name: Some("Acme & Co".into()),
            footer: Some("1 Main St\nLagos".into()),
            ..Brand::default()
        };
        let html = render(&brand, Some("Body"), None).unwrap();
        assert!(html.contains("color:#1f2937;\"><strong>Acme &amp; Co</strong></span>"), "{html}");
        assert!(html.contains("Kind regards,<br>Acme &amp; Co"), "{html}");
        assert!(html.contains("<strong>Acme &amp; Co</strong><br>1 Main St<br>Lagos"), "{html}");

        let signed = Brand { signature: Some("Jane Doe\nHR Manager".into()), ..brand };
        let html = render(&signed, Some("Body"), None).unwrap();
        assert!(html.contains("Jane Doe<br>HR Manager"), "{html}");
        assert!(!html.contains("Kind regards"), "the company's own signature replaces the default");
    }

    #[test]
    fn brand_values_are_applied_and_bad_ones_ignored() {
        let brand = Brand {
            logo_url: Some("https://x.com/l.png\"onerror=\"x".into()),
            button_color: Some("#0a7".into()),
            background_color: Some("red;background:url(x)".into()),
            signature: Some("<b>Ann</b>".into()),
            ..Brand::default()
        };
        let html = render(&brand, None, Some(r##"<p>Hi</p><p><a class="button" href="#">Go</a></p><p>Bye</p>"##)).unwrap();
        assert!(
            html.contains(r##"<p>Hi</p><table role="presentation""##)
                && html.contains(r##"<td bgcolor="#0a7" style="padding:11px 24px;"><a class="button" href="#" style="color:#ffffff;"##)
                && html.contains("<strong>Go</strong></a></td></tr></table></td></tr></table><p>Bye</p>"),
            "the link becomes a table button, without the paragraph around it: {html}"
        );
        let later = render(&brand, None, Some(r##"<a href="#" class="button">Go</a> <b class="button">x</b>"##)).unwrap();
        assert!(
            later.contains(r##"<a href="#" class="button" style="color:#ffffff;"##)
                && later.contains(r##"<b class="button">x</b>"##),
            "the class may follow other attributes; only links become buttons: {later}"
        );
        assert!(html.contains("bgcolor=\"#f3f4f6\""), "invalid colour falls back");
        assert!(html.contains("l.png&quot;onerror"), "logo url is escaped");
        assert!(html.contains("&lt;b&gt;Ann"), "signature is escaped");
    }

    #[test]
    fn a_whole_document_or_no_body_is_left_alone() {
        let doc = "<!DOCTYPE html><HTML><body>x</body></HTML>";
        assert_eq!(render(&Brand::default(), None, Some(doc)).as_deref(), Some(doc));
        assert_eq!(render(&Brand::default(), None, None), None);
    }
}
