//! Queue invite / password-reset emails for organization user management.

use serde_json::json;


#[derive(Debug, Clone)]
pub struct MailResult {
    pub email_sent: bool,
    pub email_error: Option<String>,
}

/// The HTML is a fragment: the kernel puts it in the company email frame when it sends it.
fn multipart_bodies(_subject_line: &str, plain: &str, html_inner: &str) -> (String, String) {
    (plain.to_string(), html_inner.to_string())
}

pub fn invite_bodies(
    org_name: &str,
    username: &str,
    password: &str,
    login_url: &str,
) -> (String, String, String) {
    let subject = format!("You have been invited to {org_name}");
    let plain = format!(
        "You have been invited to {org_name}.\n\n\
         Username: {username}\n\
         Temporary password: {password}\n\n\
         Sign in: {login_url}\n\
         Change your password after your first login.\n"
    );
    let inner = format!(
        r#"<p>You have been invited to <strong>{org}</strong>.</p>
<p style="font-family:'Courier New',Courier,monospace;font-size:14px;">
Username: {user}<br>Temporary password: {pass}
</p>
<p><a href="{url}" class="button">Sign in</a></p>
<p style="font-size:13px;color:#555555;">Change your password after your first login.</p>"#,
        org = html_escape(org_name),
        user = html_escape(username),
        pass = html_escape(password),
        url = html_escape(login_url),
    );
    let (plain, html) = multipart_bodies(&subject, &plain, &inner);
    (subject, plain, html)
}

pub fn reset_bodies(
    org_name: &str,
    reset_url: &str,
    expires_note: &str,
) -> (String, String, String) {
    let subject = format!("Reset your password for {org_name}");
    let plain = format!(
        "Reset your password for {org_name}.\n\n\
         Open this link ({expires_note}):\n{reset_url}\n\n\
         If you did not expect this, you can ignore the message.\n"
    );
    let inner = format!(
        r#"<p>Reset your password for <strong>{org}</strong>.</p>
<p style="font-size:13px;color:#555555;">{note}</p>
<p><a href="{url}" class="button">Choose a new password</a></p>
<p style="font-size:13px;color:#555555;">If you did not expect this, you can ignore the message.</p>"#,
        org = html_escape(org_name),
        note = html_escape(expires_note),
        url = html_escape(reset_url),
    );
    let (plain, html) = multipart_bodies(&subject, &plain, &inner);
    (subject, plain, html)
}

pub fn account_invite_bodies(
    org_name: &str,
    invite_url: &str,
    expires_note: &str,
) -> (String, String, String) {
    let subject = format!("Create your account for {org_name}");
    let plain = format!(
        "Create your account for {org_name}.\n\n\
         Open this link ({expires_note}):\n{invite_url}\n\n\
         If you did not expect this, you can ignore the message.\n"
    );
    let inner = format!(
        r#"<p>Create your account for <strong>{org}</strong>.</p>
<p style="font-size:13px;color:#555555;">{note}</p>
<p><a href="{url}" class="button">Choose a password</a></p>
<p style="font-size:13px;color:#555555;">If you did not expect this, you can ignore the message.</p>"#,
        org = html_escape(org_name),
        note = html_escape(expires_note),
        url = html_escape(invite_url),
    );
    let (plain, html) = multipart_bodies(&subject, &plain, &inner);
    (subject, plain, html)
}

pub fn joined_bodies(org_name: &str, login_url: &str) -> (String, String, String) {
    let subject = format!("You have been added to {org_name}");
    let plain = format!(
        "You have been added to {org_name}.\n\n\
         Sign in with your existing account:\n{login_url}\n"
    );
    let inner = format!(
        r#"<p>You have been added to <strong>{org}</strong>.</p>
<p><a href="{url}" class="button">Sign in</a></p>
<p style="font-size:13px;color:#555555;">Use the password you already have.</p>"#,
        org = html_escape(org_name),
        url = html_escape(login_url),
    );
    let (plain, html) = multipart_bodies(&subject, &plain, &inner);
    (subject, plain, html)
}

/// The code that proves the address is theirs.
pub fn code_bodies(code: &str) -> (String, String, String) {
    (
        format!("{code} is your code"),
        format!("Your code is {code}\n\nIt works for 15 minutes. If you did not try to create an account, ignore this message.\n"),
        format!(
            "<p>Your code is</p><p style=\"font-size:28px;letter-spacing:4px;\"><strong>{code}</strong></p>\
             <p style=\"font-size:13px;color:#555555;\">It works for 15 minutes. If you did not try to create an account, ignore this message.</p>"
        ),
    )
}

/// Someone tried to create an account with an address that has one: only the address's owner is told.
pub fn has_account_bodies(login_url: &str) -> (String, String, String) {
    (
        "You already have an account".into(),
        format!(
            "Someone tried to create an account with this email address, but you already have one.\n\nSign in: {login_url}\n\n\
             If it was not you, you need not do anything.\n"
        ),
        format!(
            "<p>Someone tried to create an account with this email address, but you already have one.</p>\
             <p><a href=\"{url}\" class=\"button\">Sign in</a></p>\
             <p style=\"font-size:13px;color:#555555;\">If it was not you, you need not do anything.</p>",
            url = html_escape(login_url),
        ),
    )
}

/// An administrator accepted or declined a request for an account.
pub fn decided_bodies(accepted: bool, login_url: &str) -> (String, String, String) {
    if !accepted {
        let text = "Your request for an account was declined.";
        return (text.trim_end_matches('.').into(), format!("{text}\n"), format!("<p>{text}</p>"));
    }
    (
        "Your account is ready".into(),
        format!("Your request was accepted. You can sign in now:\n{login_url}\n"),
        format!(
            "<p>Your request was accepted. You can sign in now.</p><p><a href=\"{}\" class=\"button\">Sign in</a></p>",
            html_escape(login_url)
        ),
    )
}

/// An invitation that works for someone with an account and for someone without.
pub fn join_bodies(org_name: &str, url: &str, code: &str) -> (String, String, String) {
    (
        format!("{org_name} invited you"),
        format!(
            "{org_name} invited you to join.\n\nOpen this link:\n{url}\n\nOr type this code in the app: {code}\n\n\
             It works once, for 7 days. If you did not expect this, ignore the message.\n"
        ),
        format!(
            "<p><strong>{org}</strong> invited you to join.</p><p><a href=\"{url}\" class=\"button\">Join</a></p>\
             <p>Or type this code in the app: <strong>{code}</strong></p>\
             <p style=\"font-size:13px;color:#555555;\">It works once, for 7 days. If you did not expect this, ignore the message.</p>",
            org = html_escape(org_name),
            url = html_escape(url),
        ),
    )
}

fn html_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The settings key holding the address people use to reach the application.
pub const DOMAIN_KEY: &str = "domain";

/// The origin (`https://app.example.com`) for what an administrator typed as the domain: a bare
/// host name (`app.example.com`, `localhost:5173`) or a full address, with any path ignored.
/// A bare host gets `https://`, except local ones, which get `http://`. `None` when it is blank
/// or not an address a link could use.
pub fn origin_from_domain(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let (scheme, rest) = match raw.split_once("://") {
        Some((scheme, rest)) => {
            let scheme = scheme.to_ascii_lowercase();
            if scheme != "http" && scheme != "https" {
                return None;
            }
            (Some(scheme), rest)
        }
        None => (None, raw),
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    if authority.is_empty()
        || !authority
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']'))
    {
        return None;
    }
    let host = authority
        .trim_start_matches('[')
        .split([']', ':'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    let local = host == "localhost"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.parse::<std::net::IpAddr>().is_ok();
    let scheme = scheme.unwrap_or_else(|| if local { "http" } else { "https" }.to_string());
    Some(format!("{scheme}://{}", authority.to_ascii_lowercase()))
}


/// Best-effort public origin for links in emails when no domain is configured.
pub fn public_base(config: &crate::config_manager::models::AetherConfig) -> String {
    let server = config.server.clone().unwrap_or_default();
    if let Some(origin) = server.csrf_trusted_origins.first() {
        return origin.trim_end_matches('/').to_string();
    }
    let host = if server.host == "0.0.0.0" {
        "127.0.0.1"
    } else {
        server.host.as_str()
    };
    format!("http://{host}:{}", server.port)
}

/// Resolve a member's email from core by user id.
pub async fn email_for_user(db: &crate::databases::Db, user_id: &str) -> Option<String> {
    let mut response = db
        .query("SELECT VALUE email FROM type::record('users', $key) LIMIT 1;")
        .bind((
            "key",
            user_id
                .strip_prefix("users:")
                .unwrap_or(user_id)
                .to_string(),
        ))
        .await
        .ok()?
        .check()
        .ok()?;
    let emails: Vec<Option<String>> = response.take(0).ok()?;
    emails.into_iter().flatten().next()
}

/// Small helper so callers can log without pulling serde_json.
pub fn log_mail(kind: &str, result: &MailResult) {
    if result.email_sent {
        log::info!("{kind} email queued");
    } else {
        log::warn!(
            "{kind} email not sent: {}",
            result.email_error.as_deref().unwrap_or("unknown")
        );
    }
    let _ = json!({});
}

#[cfg(test)]
mod domain_tests {
    use super::origin_from_domain;

    #[test]
    fn a_bare_host_gets_https() {
        assert_eq!(
            origin_from_domain("app.example.com").as_deref(),
            Some("https://app.example.com")
        );
        assert_eq!(
            origin_from_domain("  App.Example.com/  ").as_deref(),
            Some("https://app.example.com")
        );
    }

    #[test]
    fn local_hosts_get_http() {
        assert_eq!(
            origin_from_domain("localhost:5173").as_deref(),
            Some("http://localhost:5173")
        );
        assert_eq!(
            origin_from_domain("192.168.1.20:7890").as_deref(),
            Some("http://192.168.1.20:7890")
        );
        assert_eq!(
            origin_from_domain("erp.local").as_deref(),
            Some("http://erp.local")
        );
    }

    #[test]
    fn a_full_address_keeps_its_scheme_and_loses_its_path() {
        assert_eq!(
            origin_from_domain("https://app.example.com/login?x=1").as_deref(),
            Some("https://app.example.com")
        );
        assert_eq!(
            origin_from_domain("http://app.example.com:8080/").as_deref(),
            Some("http://app.example.com:8080")
        );
    }

    #[test]
    fn refuses_what_a_link_cannot_use() {
        for bad in [
            "",
            "   ",
            "ftp://example.com",
            "javascript:alert(1)",
            "exa mple.com",
            "https://",
            "//evil",
            "https://user@",
        ] {
            assert_eq!(origin_from_domain(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn credentials_in_the_address_are_dropped() {
        assert_eq!(
            origin_from_domain("https://admin:pw@app.example.com").as_deref(),
            Some("https://app.example.com")
        );
    }
}
